use aws_lc_rs::signature::{KeyPair as _, ML_DSA_65_SIGNING, PqdsaKeyPair};
use base64::{Engine as _, engine::general_purpose::STANDARD};
// API client functions
use crate::git::{git_head_sha, git_remote_url};
use crate::state::{read_local_annotations, read_local_episodes};
use hackai_schema::routes;
use reqwest::blocking::Client;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyncCommitClaim {
    pub sha: String,
    pub tree_hash: String,
    pub committed_at_millis: i64,
    pub files_changed: u32,
    pub lines_added: u32,
    pub lines_deleted: u32,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SyncPayload {
    /// Stable id for this queued batch; retries are idempotent on the server.
    #[serde(default)]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub snapshot_at_ms: Option<i64>,
    /// SHA-256 of the locally installed, agent-readable annotation policy.
    pub annotation_policy_sha256: String,
    /// SHA-256 of the running HackAI release, verified against the server's
    /// admin-managed trusted-release registry.
    pub cli_release_sha256: String,
    /// Hashes of the installed first-party harness adapters, keyed by harness.
    pub adapter_sha256: BTreeMap<String, String>,
    /// Local folder name only; never an absolute path.
    pub project_name: Option<String>,
    pub remote_url: Option<String>,
    pub head_sha: Option<String>,
    /// Recent commit claims for server-side GitHub cross-checking. No commit
    /// messages, author identities, paths, or source content are included.
    #[serde(default)]
    pub commits: Vec<SyncCommitClaim>,
    pub annotations: Vec<Value>,
    pub episodes: Vec<Value>,
    #[serde(default)]
    pub token_usage: Vec<hackai_schema::SessionTokenUsage>,
    /// Daily aggregate prompt metrics only; raw prompt text never syncs.
    pub prompt_metrics: Vec<Value>,
    /// Stripped harness events; never includes prompt text.
    pub prompt_events: Vec<Value>,
    /// Stripped tool/lifecycle hook records. Advisory telemetry, not time credit.
    #[serde(default)]
    pub harness_events: Vec<Value>,
    /// Explicit opt-in agent coaching notes, capped at 50 words each.
    #[serde(default)]
    pub user_feedback: Vec<Value>,
    /// SHA-256 digests only. Raw hardware identifiers never leave the device.
    #[serde(default)]
    pub hardware_hashes: BTreeMap<String, String>,
    #[serde(default = "environment_class")]
    pub environment_class: String,
}

#[derive(Debug, Default)]
pub struct LocalConfig {
    pub server_url: Option<String>,
    pub api_key: Option<String>,
}

const MAX_LOCAL_CONFIG_BYTES: u64 = 65_536;
const MAX_API_KEY_BYTES: usize = 8_192;

/// Read the deliberately small, line-oriented `.hackai.cfg` format. Values
/// are never logged; users should keep this file out of version control.
pub fn read_local_config(root: &Path) -> io::Result<LocalConfig> {
    let path = root.join(".hackai.cfg");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                ".hackai.cfg must be a regular file, not a link or special file",
            ));
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(LocalConfig::default());
        }
        Err(error) => return Err(error),
    };
    #[cfg(not(unix))]
    let _ = metadata;
    let file = fs::File::open(&path)?;
    #[cfg(unix)]
    {
        let opened_metadata = file.metadata()?;
        if opened_metadata.dev() != metadata.dev() || opened_metadata.ino() != metadata.ino() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                ".hackai.cfg changed while it was being opened",
            ));
        }
        if opened_metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                ".hackai.cfg must not be a hard link",
            ));
        }
        if opened_metadata.permissions().mode() & 0o077 != 0 {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }
    #[cfg(windows)]
    {
        let current = fs::symlink_metadata(&path)?;
        if current.file_type().is_symlink()
            || !current.is_file()
            || !crate::state::path_matches_open_file(&path, &file)?
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                ".hackai.cfg changed while it was being opened",
            ));
        }
    }
    let mut contents = String::new();
    file.take(MAX_LOCAL_CONFIG_BYTES + 1)
        .read_to_string(&mut contents)?;
    if contents.len() as u64 > MAX_LOCAL_CONFIG_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            ".hackai.cfg exceeds the size limit",
        ));
    }
    let mut config = LocalConfig::default();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches(['"', '\'']);
        match key.trim() {
            "api_key" | "token" => config.api_key = Some(value.to_owned()),
            "server_url" | "server" => config.server_url = Some(value.to_owned()),
            _ => {}
        }
    }
    Ok(config)
}

pub fn write_local_api_key(root: &Path, api_key: &str, server_url: &str) -> io::Result<()> {
    let api_key = validate_api_key(api_key, true)?;
    let server_url = normalize_server_url(server_url)?;
    crate::state::exclude_local_config(root)?;
    let temporary = root.join(format!(".hackai.cfg.{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let written = writeln!(file, "api_key={api_key}\nserver_url={server_url}");
    drop(file);
    let destination = root.join(".hackai.cfg");
    let result = written.and_then(|()| crate::state::replace_file(&temporary, &destination));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn validate_api_key(api_key: &str, allow_empty: bool) -> io::Result<&str> {
    let key = api_key.trim();
    if (!allow_empty && key.is_empty())
        || key.len() > MAX_API_KEY_BYTES
        || !key.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "API key must be a printable, single-line value within the size limit",
        ));
    }
    Ok(key)
}

const DEFAULT_SERVER: &str = "https://hackai.crabby605.hackclub.app";

fn normalize_server_url(value: &str) -> io::Result<String> {
    let url = reqwest::Url::parse(value.trim()).map_err(io::Error::other)?;
    let host = url.host_str().unwrap_or_default();
    let ip_host = host.trim_start_matches('[').trim_end_matches(']');
    let local_host = host == "localhost"
        || host.ends_with(".localhost")
        || ip_host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || (url.scheme() == "http" && !local_host)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid HackAI server URL",
        ));
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

fn api_url(server_url: &str, path: &str) -> io::Result<String> {
    if !path.starts_with('/')
        || path.contains(['?', '#', '\\'])
        || path.split('/').any(|segment| matches!(segment, "." | ".."))
        || path.bytes().any(|byte| byte.is_ascii_control())
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid HackAI API path",
        ));
    }
    Ok(format!("{}{}", normalize_server_url(server_url)?, path))
}

pub fn resolve_server_url(config: &LocalConfig) -> io::Result<String> {
    let override_url = std::env::var("HACKAI_SERVER_URL")
        .ok()
        .filter(|value| !value.trim().is_empty());
    normalize_server_url(
        override_url
            .as_deref()
            .or(config.server_url.as_deref())
            .unwrap_or(DEFAULT_SERVER),
    )
}

/// Environment credentials apply to the selected server. Stored credentials
/// apply only to the server where they were saved.
pub fn read_account_config(root: &Path) -> io::Result<LocalConfig> {
    let config = read_local_config(root)?;
    if let Some(home) = dirs::home_dir().filter(|home| home != root) {
        let fallback = read_local_config(&home)?;
        return merge_account_config(config, fallback);
    }
    Ok(config)
}

fn merge_account_config(mut project: LocalConfig, account: LocalConfig) -> io::Result<LocalConfig> {
    let account_url =
        normalize_server_url(account.server_url.as_deref().unwrap_or(DEFAULT_SERVER))?;
    if account.api_key.is_some() && resolve_server_url(&project)? == account_url {
        // Prefer one account credential for every project on this device.
        // A blank home key is an intentional logout marker and suppresses
        // older project-local keys for that same server.
        project.api_key = account.api_key;
        if project.server_url.is_none() {
            project.server_url = account.server_url;
        }
    }
    Ok(project)
}

pub fn account_config_root(fallback: &Path) -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| fallback.to_path_buf())
}

pub fn resolve_credentials(root: &Path) -> io::Result<(String, String)> {
    let config = read_account_config(root)?;
    let server_url = resolve_server_url(&config)?;
    let environment_key = std::env::var("HACKAI_API_KEY")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    let token = select_api_key(
        &server_url,
        config.server_url.as_deref(),
        config.api_key.as_deref(),
        environment_key.as_deref(),
    )?;
    Ok((server_url, token))
}

fn select_api_key(
    server_url: &str,
    saved_server_url: Option<&str>,
    saved_key: Option<&str>,
    environment_key: Option<&str>,
) -> io::Result<String> {
    // An explicit environment override is scoped to HACKAI_SERVER_URL (or the
    // configured default), so it takes precedence over a project/home key.
    if let Some(key) = environment_key.map(str::trim).filter(|key| !key.is_empty()) {
        return Ok(validate_api_key(key, false)?.to_owned());
    }
    let saved_key = saved_key.map(str::trim).filter(|key| !key.is_empty());
    let saved_server = normalize_server_url(saved_server_url.unwrap_or(DEFAULT_SERVER))?;
    if saved_key.is_some() && saved_server != server_url {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "saved API key belongs to another server; check HACKAI_SERVER_URL and .hackai.cfg",
        ));
    }
    saved_key
        .map(|key| validate_api_key(key, false).map(str::to_owned))
        .transpose()?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "no API key configured; check .hackai.cfg or HACKAI_API_KEY",
            )
        })
}

pub fn clear_local_api_key(root: &Path) -> io::Result<()> {
    let local = read_local_config(root)?;
    let account = read_account_config(root)?;
    let (marker_server, signing_key) = logout_values(&local, &account)?;
    write_local_api_key(root, "", &marker_server)?;
    if let Some((server, token)) = signing_key {
        remove_upload_key(&server, &token)?;
    }
    Ok(())
}

fn logout_values(
    local: &LocalConfig,
    account: &LocalConfig,
) -> io::Result<(String, Option<(String, String)>)> {
    let account_server =
        normalize_server_url(account.server_url.as_deref().unwrap_or(DEFAULT_SERVER))?;
    let marker_server = normalize_server_url(
        local
            .server_url
            .as_deref()
            .or(account.server_url.as_deref())
            .unwrap_or(DEFAULT_SERVER),
    )?;
    let signing_key = account
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(|token| validate_api_key(token, false).map(|token| (account_server, token.to_owned())))
        .transpose()?;
    Ok((marker_server, signing_key))
}

pub fn api_request(
    server_url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> io::Result<Value> {
    api_request_inner(server_url, token, method, path, body, false)
}

fn api_request_inner(
    server_url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
    sign: bool,
) -> io::Result<Value> {
    validate_api_key(token, false)?;
    let normalized = if path.starts_with("/api/v1/") || path.starts_with("/api/v2/") {
        path.to_owned()
    } else if path.starts_with("/v1/") {
        format!("/api{path}")
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "API path must begin with /api/v1/, /api/v2/, or /v1/",
        ));
    };
    let request_url = api_url(server_url, &normalized)?;
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(io::Error::other)?;
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid HTTP method"))?;
    let method_label = method.as_str().to_owned();
    let mut request = client
        .request(method, request_url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(30));
    if let Some(body) = body {
        if sign {
            let key = required_upload_key(server_url, token)?;
            let encoded = serde_json::to_vec(&body).map_err(io::Error::other)?;
            let message =
                upload_message(token, method_label.as_str(), normalized.as_str(), &encoded);
            let mut signature = vec![0; ML_DSA_65_SIGNING.signature_len()];
            let signature_length = key
                .sign(&message, &mut signature)
                .map_err(|_| io::Error::other("could not sign upload with ML-DSA-65"))?;
            signature.truncate(signature_length);
            request = request
                .header("x-hackai-upload-signature", STANDARD.encode(signature))
                .header("content-type", "application/json")
                .body(encoded);
        } else {
            request = request.json(&body);
        }
    }
    let response = request
        .send()
        .map_err(|error| io::Error::other(format!("API request failed: {error}")))?;
    let status = response.status();
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok());
    const MAX_RESPONSE_BYTES: u64 = 1_048_576;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES)
    {
        return Err(io::Error::other("API response exceeds size limit"));
    }
    let mut text = String::new();
    response
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| io::Error::other(format!("invalid API response: {error}")))?;
    if text.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(io::Error::other("API response exceeds size limit"));
    }
    let value: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    if !status.is_success() {
        let detail = api_error_detail(&value).unwrap_or_else(|| "no error details".to_owned());
        let hint = match status.as_u16() {
            401 if normalized == hackai_schema::routes::UPLOAD => {
                " The upload was rejected. Your account token may still be valid; run `hackai sync` again to refresh the local signing-key registration."
            }
            401 => {
                " The server rejected this API key. HackAI has left your saved key and local activity untouched. Check that this CLI is pointed at the account and server shown in Settings; sign in again only if you intentionally replaced the key."
            }
            404 => " Check the server URL and whether its proxy routes this API path.",
            _ => "",
        };
        let message = format!(
            "{method_label} {server_url}{normalized} returned HTTP {status}: {detail}.{hint}{}",
            retry_after
                .filter(|_| status.as_u16() == 429)
                .map_or_else(String::new, |seconds| format!(" Try again in {seconds}s."))
        );
        let kind = api_error_kind(status);
        return Err(io::Error::new(kind, message));
    }
    Ok(value)
}

fn api_error_kind(status: reqwest::StatusCode) -> io::ErrorKind {
    match status.as_u16() {
        401 | 403 => io::ErrorKind::PermissionDenied,
        400 | 404 | 405 | 409 | 410 | 413 | 415 | 422 => io::ErrorKind::InvalidData,
        _ => io::ErrorKind::Other,
    }
}

fn api_error_detail(value: &Value) -> Option<String> {
    let detail = ["error", "message", "detail", "title"]
        .iter()
        .find_map(|key| value.get(key).and_then(Value::as_str))
        .or_else(|| value.as_str())?;
    let sanitized = detail
        .chars()
        .filter(|character| !character.is_control())
        .take(180)
        .collect::<String>();
    (!sanitized.trim().is_empty()).then_some(sanitized)
}

/// Build sync payload using event log cursors for incremental upload.
/// Returns (payload, new_cursors).
pub fn build_sync_payload(
    repo_root: &Path,
) -> io::Result<(SyncPayload, crate::state::EventLogCursors)> {
    build_sync_payload_with(repo_root, true)
}

/// `compact_codes` selects the numeric transcript wire format. Servers that do
/// not understand the codes reject the batch; the caller falls back to labels
/// once and remembers that choice for the server.
pub fn build_sync_payload_with(
    repo_root: &Path,
    compact_codes: bool,
) -> io::Result<(SyncPayload, crate::state::EventLogCursors)> {
    let snapshot_at_ms = crate::state::clock_millis()?;
    let cursors = crate::state::read_event_log_cursors(repo_root)?;
    let (prompt_events, prompt_offset) =
        crate::state::read_event_log_since(repo_root, "prompt-events.jsonl", &cursors.prompt)?;
    let prompt_events = prompt_events
        .into_iter()
        .map(strip_local_prompt_features)
        .collect();
    let (harness_events, harness_offset) =
        crate::state::read_event_log_since(repo_root, "harness-events.jsonl", &cursors.harness)?;
    let (user_feedback, feedback_offset) =
        crate::state::read_event_log_since(repo_root, "user-feedback.jsonl", &cursors.feedback)?;

    // The server only uses GitHub remotes. Others can hold local paths or
    // passwords, so they stay on this device.
    let remote_url = git_remote_url(repo_root)
        .ok()
        .filter(|url| crate::git::github_repo_name(url).is_some())
        .unwrap_or_default();
    let head_sha = git_head_sha(repo_root).unwrap_or_default();
    let annotations = read_local_annotations(repo_root)?;
    let mut episodes = read_local_episodes(repo_root)?;
    if compact_codes && std::env::var_os("HACKAI_TRANSCRIPT_LABELS").is_none() {
        compact_transcript_turns(&mut episodes);
    }
    let prompt_metrics = read_prompt_metrics(repo_root);
    let week_ago_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis()
        .try_into()
        .unwrap_or(i64::MAX)
        .saturating_sub(7 * 24 * 60 * 60 * 1000);
    let commits = hackai_gitx::commits_since(repo_root, week_ago_millis)
        .unwrap_or_default()
        .into_iter()
        .take(100)
        .map(|commit| SyncCommitClaim {
            sha: commit.sha.0,
            tree_hash: commit.tree,
            committed_at_millis: commit.committed_at_millis,
            files_changed: commit.files_changed,
            lines_added: commit.lines_added,
            lines_deleted: commit.lines_deleted,
        })
        .collect();

    let new_cursors = crate::state::EventLogCursors {
        prompt: prompt_offset,
        harness: harness_offset,
        feedback: feedback_offset,
    };

    Ok((
        SyncPayload {
            batch_id: Some(uuid::Uuid::new_v4().to_string()),
            snapshot_at_ms: Some(snapshot_at_ms),
            annotation_policy_sha256: annotation_policy_sha256(repo_root)?,
            cli_release_sha256: cli_release_sha256()?,
            adapter_sha256: adapter_sha256(repo_root),
            project_name: repo_root
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned),
            remote_url: Some(remote_url),
            head_sha: Some(head_sha),
            commits,
            annotations,
            episodes,
            token_usage: crate::state::read_token_usage(repo_root)?,
            prompt_metrics,
            prompt_events,
            harness_events,
            user_feedback,
            hardware_hashes: hardware_hashes(),
            environment_class: environment_class(),
        },
        new_cursors,
    ))
}

/// Replace the categorical transcript labels with their stable numeric wire
/// codes. The vocabulary is fixed at classification time, so this is a pure
/// size win; servers and the dashboard map the codes back to sentences.
fn compact_transcript_turns(episodes: &mut [Value]) {
    for episode in episodes {
        let Some(turns) = episode
            .get_mut("transcript_turns")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        for turn in turns {
            let Some(object) = turn.as_object_mut() else {
                continue;
            };
            for (field, encode) in [
                (
                    "user_act",
                    hackai_schema::transcript_code::encode_user_act as fn(&str) -> Option<u8>,
                ),
                (
                    "agent_state",
                    hackai_schema::transcript_code::encode_agent_state,
                ),
                (
                    "new_information",
                    hackai_schema::transcript_code::encode_new_information,
                ),
                (
                    "verification",
                    hackai_schema::transcript_code::encode_verification,
                ),
            ] {
                if let Some(code) = object.get(field).and_then(Value::as_str).and_then(encode) {
                    object.insert(field.to_owned(), Value::from(code));
                }
            }
        }
    }
}

fn strip_local_prompt_features(mut event: Value) -> Value {
    if let Some(object) = event.as_object_mut() {
        object.remove("prompt_features");
    }
    event
}

fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|value| !value.is_empty())
}

/// Collect machine identifiers locally and immediately hash each value. The
/// returned map contains no raw serial number, asset tag, or fingerprint.
fn hardware_hashes() -> BTreeMap<String, String> {
    let mut raw = BTreeMap::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(value) = command_output("ioreg", &["-rd1", "-c", "IOPlatformExpertDevice"]) {
            for (label, key) in [
                ("fingerprint", "IOPlatformUUID"),
                ("serial_number", "IOPlatformSerialNumber"),
            ] {
                if let Some(value) = value
                    .lines()
                    .find(|line| line.contains(key))
                    .and_then(|line| line.split('"').nth(3))
                {
                    raw.insert(label, value.to_owned());
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        for (label, path) in [
            ("fingerprint", "/etc/machine-id"),
            ("serial_number", "/sys/class/dmi/id/product_serial"),
            ("asset_tag", "/sys/class/dmi/id/chassis_asset_tag"),
        ] {
            if let Ok(value) = fs::read_to_string(path) {
                let value = value.trim();
                if !value.is_empty() {
                    raw.insert(label, value.to_owned());
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(value) = command_output("wmic", &["csproduct", "get", "uuid", "/value"]) {
            if let Some(value) = value.lines().find_map(|line| line.strip_prefix("UUID=")) {
                raw.insert("fingerprint", value.to_owned());
            }
        }
    }
    raw.into_iter()
        .map(|(label, value)| (label.to_owned(), sha256_hex(&value)))
        .collect()
}

pub(crate) fn environment_class() -> String {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("WSL_INTEROP").is_some()
            || fs::read_to_string("/proc/version")
                .is_ok_and(|v| v.to_ascii_lowercase().contains("microsoft"))
        {
            return "wsl".to_owned();
        }
        if std::path::Path::new("/.dockerenv").exists()
            || fs::read_to_string("/proc/1/cgroup")
                .is_ok_and(|v| v.contains("docker") || v.contains("kubepods"))
        {
            return "container".to_owned();
        }
        if fs::read_to_string("/sys/class/dmi/id/sys_vendor").is_ok_and(|v| {
            let v = v.to_ascii_lowercase();
            v.contains("vmware")
                || v.contains("virtualbox")
                || v.contains("qemu")
                || v.contains("microsoft")
        }) {
            return "vm".to_owned();
        }
    }
    #[cfg(target_os = "macos")]
    if std::env::var_os("CODESPACES").is_some() {
        return "cloud_dev_env".to_owned();
    }
    "physical".to_owned()
}

fn cli_release_sha256() -> io::Result<String> {
    if let Some(value) = std::env::var_os("HACKAI_RELEASE_SHA256") {
        return Ok(value.to_string_lossy().to_ascii_lowercase());
    }
    let executable = std::env::current_exe()?;
    Ok(hex::encode(Sha256::digest(fs::read(executable)?)))
}

fn adapter_sha256(repo_root: &Path) -> BTreeMap<String, String> {
    [
        ("codex", ".codex/hooks.json"),
        ("claude-code", ".claude/settings.local.json"),
        ("antigravity", ".agents/hooks.json"),
        ("opencode", ".opencode/plugins/hackai.ts"),
        ("cursor", ".cursor/hooks.json"),
        ("windsurf", ".windsurf/hooks.json"),
    ]
    .into_iter()
    .filter_map(|(harness, relative)| {
        crate::state::read_regular_file_limited(
            &repo_root.join(relative),
            1_048_576,
            "harness adapter config",
        )
        .ok()
        .map(|bytes| (harness.to_owned(), hex::encode(Sha256::digest(bytes))))
    })
    .collect()
}

pub(crate) fn read_prompt_metrics(repo_root: &Path) -> Vec<Value> {
    let Ok(Some(content)) =
        crate::state::read_state_bytes(repo_root, "prompt-events.jsonl", 536_870_912)
    else {
        return Vec::new();
    };
    let mut days: BTreeMap<u64, (u64, u64, u64)> = BTreeMap::new();
    for line in content.split(|byte| *byte == b'\n') {
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let Some(recorded_at_ms) = record.get("occurred_at_unix_ms").and_then(Value::as_u64) else {
            continue;
        };
        if recorded_at_ms > 253_402_300_799_999 {
            continue;
        }
        let Some(signals) = record.get("signals").filter(|signals| signals.is_object()) else {
            continue;
        };
        let level = signals
            .get("ai_coding_prompt_proficiency")
            .and_then(Value::as_str);
        let proficiency = match level {
            Some("low") => 0,
            Some("medium") => 500,
            Some("high") => 1_000,
            _ => 500,
        };
        let slop = signals
            .pointer("/slop_likelihood/likelihood_permille")
            .and_then(Value::as_u64)
            .filter(|value| *value <= 1000)
            .unwrap_or(0);
        let recorded_at = recorded_at_ms / 1_000;
        let day = recorded_at / 86_400 * 86_400;
        let metric = days.entry(day).or_default();
        metric.0 += 1;
        metric.1 += proficiency;
        metric.2 += slop;
    }
    days.into_iter().map(|(day_start_unix, (prompt_count, proficiency_sum_permille, slop_sum_permille))| {
        json!({"day_start_unix": day_start_unix, "prompt_count": prompt_count, "proficiency_sum_permille": proficiency_sum_permille, "slop_sum_permille": slop_sum_permille})
    }).collect()
}

/// Hash the policy without including its contents in any payload.
/// The installer/harness may set `HACKAI_POLICY_PATH`; the repository path
/// keeps local development usable.
fn annotation_policy_sha256(repo_root: &Path) -> io::Result<String> {
    let path: PathBuf = std::env::var_os("HACKAI_POLICY_PATH")
        .map(Into::into)
        .or_else(|| {
            let project = repo_root.join("annotations/SKILL.md");
            project.exists().then_some(project)
        })
        .or_else(|| dirs::home_dir().map(|home| home.join(".config/hackai/SKILL.md")))
        .unwrap_or_else(|| repo_root.join("annotations/SKILL.md"));
    let bytes = crate::state::read_regular_file_limited(&path, 1_048_576, "annotation policy")?;
    Ok(hex::encode(Sha256::digest(bytes)))
}

const SYNC_PAYLOAD_LIMIT: usize = 4_718_592; // 4.5 MiB, leaves headroom under server 5 MiB limit
const EVIDENCE_BUNDLE_LIMIT: usize = 4_718_592; // 4.5 MiB

pub fn sync_to_server(server_url: &str, token: &str, payload: SyncPayload) -> io::Result<Value> {
    let (batches, deferred) = split_sync_payload(payload, SYNC_PAYLOAD_LIMIT)?;
    let mut result = Value::Null;
    let mut counts = BTreeMap::<String, u64>::new();
    for batch in batches {
        let response = send_sync_batch(server_url, token, &batch)?;
        if let Some(fields) = response.as_object() {
            for (name, value) in fields {
                if name.ends_with("_synced")
                    && let Some(count) = value.as_u64()
                {
                    let total = counts.entry(name.clone()).or_default();
                    *total = total.saturating_add(count);
                }
            }
        }
        result = response;
    }
    for (name, count) in counts {
        result[name] = json!(count);
    }
    result["episodes_deferred"] = json!(deferred);
    Ok(result)
}

/// Partition the immutable snapshot below the server's 5 MiB request limit.
/// Child IDs are deterministic, so a partially acknowledged upload is safe
/// to retry without reapplying its successful children.
fn split_sync_payload(payload: SyncPayload, limit: usize) -> io::Result<(Vec<SyncPayload>, usize)> {
    let mut template = serde_json::to_value(payload).map_err(io::Error::other)?;
    let mut records = Vec::new();
    for key in [
        "annotations",
        "episodes",
        "token_usage",
        "prompt_metrics",
        "prompt_events",
        "harness_events",
        "user_feedback",
    ] {
        if let Some(items) = template[key].as_array_mut() {
            records.extend(std::mem::take(items).into_iter().map(|value| (key, value)));
        }
    }
    let overhead = serde_json::to_vec(&template)
        .map_err(io::Error::other)?
        .len()
        + 128;
    if overhead >= limit {
        return Err(io::Error::other("sync metadata exceeds upload limit"));
    }
    let mut chunk = template.clone();
    let mut size = overhead;
    let mut chunks = Vec::new();
    let mut deferred = 0;
    for (key, value) in records {
        let bytes = serde_json::to_vec(&value).map_err(io::Error::other)?.len() + 1;
        let too_many_turns = value
            .get("transcript_turns")
            .and_then(Value::as_array)
            .is_some_and(|turns| turns.len() > hackai_schema::routes::MAX_TRANSCRIPT_TURNS);
        if key == "episodes" && (overhead + bytes > limit || too_many_turns) {
            deferred += 1;
            continue;
        }
        if overhead + bytes > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("one {key} record exceeds the upload limit; retained locally"),
            ));
        }
        if size + bytes > limit {
            chunks.push(chunk);
            chunk = template.clone();
            size = overhead;
        }
        if let Some(items) = chunk[key].as_array_mut() {
            items.push(value);
        }
        size += bytes;
    }
    chunks.push(chunk);
    let multipart = chunks.len() > 1 || deferred > 0;
    let batches = chunks
        .into_iter()
        .enumerate()
        .map(|(index, mut chunk)| {
            if multipart || chunk["batch_id"].is_null() {
                let bytes = serde_json::to_vec(&chunk).map_err(io::Error::other)?;
                let mut hash = Sha256::new();
                hash.update(index.to_string().as_bytes());
                hash.update(bytes);
                chunk["batch_id"] = json!(hex::encode(hash.finalize()));
            }
            serde_json::from_value(chunk).map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok((batches, deferred))
}

fn send_sync_batch(server_url: &str, token: &str, payload: &SyncPayload) -> io::Result<Value> {
    let request = serde_json::to_value(payload).map_err(io::Error::other)?;
    let body = api_request_inner(
        server_url,
        token,
        "POST",
        routes::UPLOAD,
        Some(request),
        true,
    )?;
    if body.get("status").and_then(Value::as_str) != Some("synced")
        || body.get("project_id").and_then(Value::as_i64).is_none()
    {
        return Err(io::Error::other(
            "server did not acknowledge sync; retained for retry",
        ));
    }
    let has_transcript_turns = payload.episodes.iter().any(|episode| {
        episode
            .get("transcript_turns")
            .and_then(Value::as_array)
            .is_some_and(|turns| !turns.is_empty())
    });
    let required_acknowledgements = [
        ("annotations_synced", !payload.annotations.is_empty()),
        ("commits_synced", !payload.commits.is_empty()),
        ("episodes_synced", !payload.episodes.is_empty()),
        ("transcript_turns_synced", has_transcript_turns),
        ("prompt_events_synced", !payload.prompt_events.is_empty()),
        ("harness_events_synced", !payload.harness_events.is_empty()),
        ("token_usage_synced", !payload.token_usage.is_empty()),
        ("prompt_metrics_synced", !payload.prompt_metrics.is_empty()),
        ("user_feedback_synced", !payload.user_feedback.is_empty()),
        (
            "hardware_review_required",
            !payload.hardware_hashes.is_empty(),
        ),
    ];
    for (field, required) in required_acknowledgements {
        if required && body.get(field).is_none() {
            return Err(io::Error::other(format!(
                "server does not acknowledge {field}; data retained for retry"
            )));
        }
    }
    if body.get("upload_receipt_status").and_then(Value::as_str) == Some("pending") {
        return Err(io::Error::other(
            "server accepted this batch but could not issue its signed upload receipt; the same batch is retained for retry",
        ));
    }
    if let Some(receipt) = body.get("upload_receipt")
        && let Err(error) = save_upload_receipt(server_url, receipt)
    {
        eprintln!("Upload accepted, but its receipt could not be saved: {error}");
    }
    Ok(body)
}

/// Upload an evidence bundle with automatic batching under the server's 5 MiB limit.
pub fn upload_evidence_bundle(server_url: &str, token: &str, bundle: Value) -> io::Result<Value> {
    let batches = split_evidence_bundle(bundle, EVIDENCE_BUNDLE_LIMIT)?;
    let mut total_events = 0_u64;
    let mut last_response = Value::Null;
    for batch in batches {
        let bundle_id = batch["bundle_id"].clone();
        let expected_count = batch["events"]
            .as_array()
            .map_or(0, |events| events.len() as u64);
        let response = api_request_inner(
            server_url,
            token,
            "POST",
            routes::EVIDENCE,
            Some(batch),
            true,
        )?;
        if let Some(receipt) = response.get("upload_receipt")
            && let Err(error) = save_upload_receipt(server_url, receipt)
        {
            eprintln!("Evidence accepted, but its receipt could not be saved: {error}");
        }
        let count = response.get("events_stored").and_then(Value::as_u64);
        let acknowledged = match response.get("status").and_then(Value::as_str) {
            Some("ingested") => count == Some(expected_count),
            Some("already_ingested") => count == Some(0),
            _ => false,
        };
        if response.get("bundle_id") != Some(&bundle_id) || !acknowledged {
            return Err(io::Error::other(
                "server did not acknowledge the evidence bundle",
            ));
        }
        if response
            .get("upload_receipt_status")
            .and_then(Value::as_str)
            == Some("pending")
        {
            return Err(io::Error::other(
                "server accepted this evidence batch but could not issue its signed upload receipt; retry the same bundle after the server signer is available",
            ));
        }
        total_events = total_events.saturating_add(count.unwrap_or_default());
        last_response = response;
    }
    last_response["events_stored"] = json!(total_events);
    Ok(last_response)
}

/// Partition an evidence bundle's events array into chunks under the size limit.
fn split_evidence_bundle(bundle: Value, limit: usize) -> io::Result<Vec<Value>> {
    let events = bundle
        .get("events")
        .and_then(Value::as_array)
        .ok_or_else(|| io::Error::other("evidence bundle missing events array"))?;
    if events.is_empty() {
        return Ok(vec![bundle]);
    }
    let mut template = bundle.clone();
    template["events"] = json!([]);
    let overhead = serde_json::to_vec(&template)
        .map_err(io::Error::other)?
        .len()
        + 64;
    if overhead >= limit {
        return Err(io::Error::other(
            "evidence bundle metadata exceeds upload limit",
        ));
    }
    let mut chunks = Vec::new();
    let mut chunk = template.clone();
    let mut size = overhead;
    for event in events {
        let bytes = serde_json::to_vec(event).map_err(io::Error::other)?.len() + 1;
        if overhead + bytes > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "one evidence event exceeds the upload limit",
            ));
        }
        if size + bytes > limit {
            chunks.push(chunk);
            chunk = template.clone();
            size = overhead;
        }
        if let Some(items) = chunk["events"].as_array_mut() {
            items.push(event.clone());
        }
        size += bytes;
    }
    chunks.push(chunk);
    if chunks.len() > 1 {
        let parent_id = bundle["bundle_id"]
            .as_str()
            .ok_or_else(|| io::Error::other("evidence bundle missing ID"))?;
        for (index, chunk) in chunks.iter_mut().enumerate() {
            chunk["bundle_id"] = json!(format!("{parent_id}-part-{}", index + 1));
        }
    }
    Ok(chunks)
}

/// Fetch the server's canonical annotation policy. The policy is public, but
/// it is always downloaded from the configured server rather than trusted
/// from a mutable local checkout.
pub fn fetch_annotation_policy(server_url: &str) -> io::Result<String> {
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(io::Error::other)?;
    let response = client
        .get(api_url(server_url, routes::POLICY)?)
        .timeout(Duration::from_secs(15))
        .send()
        .map_err(|error| io::Error::other(format!("policy request failed: {error}")))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!(
            "policy request failed: HTTP {}",
            response.status()
        )));
    }
    let bytes = tokio_rt_blocking_response(response, 262_144, "policy")?;
    String::from_utf8(bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid policy text: {error}"),
        )
    })
}

pub async fn api_get_projects(server_url: &str, token: &str) -> io::Result<Vec<Value>> {
    validate_api_key(token, false)?;
    let client = user_api_client(Duration::from_secs(30))?;
    let resp = client
        .get(api_url(server_url, "/api/v1/projects")?)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    let body: Value = response_json_limited(resp, 4_194_304).await?;
    Ok(body.as_array().cloned().unwrap_or_default())
}

pub async fn api_delete_project(server_url: &str, token: &str, project_id: &str) -> io::Result<()> {
    validate_api_key(token, false)?;
    if project_id.is_empty() || !project_id.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "project ID must contain only decimal digits",
        ));
    }
    let client = user_api_client(Duration::from_secs(30))?;
    let resp = client
        .delete(api_url(
            server_url,
            &format!("/api/v1/projects/{project_id}"),
        )?)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    Ok(())
}

pub async fn api_merge_projects(
    server_url: &str,
    token: &str,
    source_id: i64,
    target_id: i64,
) -> io::Result<Value> {
    validate_api_key(token, false)?;
    let client = user_api_client(Duration::from_secs(30))?;
    let resp = client
        .post(api_url(server_url, "/api/v1/projects/merge")?)
        .bearer_auth(token)
        .json(&json!({ "source_project_id": source_id, "target_project_id": target_id }))
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    response_json_limited(resp, 1_048_576).await
}

fn save_upload_receipt(server: &str, receipt: &Value) -> io::Result<()> {
    let directory = dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("local data directory unavailable"))?
        .join("hackai")
        .join("upload-receipts");
    fs::create_dir_all(&directory)?;
    let bytes = serde_json::to_vec_pretty(&json!({"server": server, "receipt": receipt}))
        .map_err(io::Error::other)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    let path = directory.join(format!("{digest}.json"));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(&path) {
        Ok(mut file) => {
            if let Err(error) = file.write_all(&bytes) {
                let _ = fs::remove_file(path);
                return Err(error);
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error),
    }
}

fn upload_key_path(server: &str, token: &str) -> io::Result<PathBuf> {
    let directory = dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("local data directory unavailable"))?;
    let identity = hex::encode(Sha256::digest(format!("{server}\0{token}").as_bytes()));
    Ok(directory
        .join("hackai")
        .join("upload-keys")
        .join(format!("{identity}.pk8")))
}

fn upload_message(token: &str, method: &str, path: &str, body: &[u8]) -> Vec<u8> {
    let token_hash = hex::encode(Sha256::digest(token.as_bytes()));
    let body_hash = hex::encode(Sha256::digest(body));
    format!("hackai-upload-v3\n{method}\n{path}\n{token_hash}\n{body_hash}").into_bytes()
}

pub fn generate_upload_key() -> io::Result<Vec<u8>> {
    PqdsaKeyPair::generate(&ML_DSA_65_SIGNING)
        .and_then(|key| key.to_pkcs8v1())
        .map(|key| key.as_ref().to_vec())
        .map_err(|_| io::Error::other("could not generate upload key"))
}

fn read_upload_key(server: &str, token: &str) -> io::Result<Option<PqdsaKeyPair>> {
    read_upload_key_bytes(server, token)?
        .map(|bytes| parse_upload_key(&bytes))
        .transpose()
}

fn read_upload_key_bytes(server: &str, token: &str) -> io::Result<Option<Vec<u8>>> {
    let path = upload_key_path(server, token)?;
    if let Some(parent) = path.parent() {
        match validate_upload_key_directory(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    read_upload_key_file(&path)
}

fn read_upload_key_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "upload signing key path is not a regular file",
            ));
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if metadata.len() > 8192 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "local upload signing key has an invalid size",
        ));
    }
    #[cfg(unix)]
    {
        if metadata.nlink() != 1 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "local upload signing key must not be a hard link",
            ));
        }
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "local upload signing key permissions are too broad; run hackai login again",
            ));
        }
    }
    #[cfg(not(unix))]
    let _ = metadata;
    let file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        let opened_metadata = file.metadata()?;
        if opened_metadata.dev() != metadata.dev() || opened_metadata.ino() != metadata.ino() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "local upload signing key changed while it was being opened",
            ));
        }
    }
    let mut bytes = Vec::new();
    file.take(8193).read_to_end(&mut bytes)?;
    if bytes.len() > 8192 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "local upload signing key has an invalid size",
        ));
    }
    parse_upload_key(&bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "local upload key is not a valid ML-DSA-65 key; run `hackai login` to replace it",
        )
    })?;
    Ok(Some(bytes))
}

fn required_upload_key(server: &str, token: &str) -> io::Result<PqdsaKeyPair> {
    read_upload_key(server, token)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this account has no local HackAI upload signing key; run `hackai login` to link this device",
        )
    })
}

pub fn ensure_upload_key(server: &str, token: &str) -> io::Result<Vec<u8>> {
    if let Some(bytes) = read_upload_key_bytes(server, token)? {
        return Ok(bytes);
    }
    let bytes = generate_upload_key()?;
    match save_upload_key(server, token, &bytes) {
        Ok(()) => Ok(bytes),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            read_upload_key_bytes(server, token)?.ok_or(error)
        }
        Err(error) => Err(error),
    }
}

pub fn remove_upload_key(server: &str, token: &str) -> io::Result<()> {
    let path = upload_key_path(server, token)?;
    if let Some(parent) = path.parent() {
        match validate_upload_key_directory(parent) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        }
    }
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "upload signing key path is not a regular file",
            ))
        }
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn parse_upload_key(bytes: &[u8]) -> io::Result<PqdsaKeyPair> {
    PqdsaKeyPair::from_pkcs8(&ML_DSA_65_SIGNING, bytes)
        .map_err(|_| io::Error::other("invalid local ML-DSA-65 upload key"))
}

pub fn save_upload_key(server: &str, token: &str, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > 8192 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "local upload signing key exceeds size limit",
        ));
    }
    parse_upload_key(bytes)?;
    let path = upload_key_path(server, token)?;
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("invalid upload key path"))?;
    ensure_upload_key_directory(parent)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn validate_upload_key_directory(directory: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "upload signing key directory is not a regular directory",
        ));
    }
    #[cfg(unix)]
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "upload signing key directory permissions are too broad",
        ));
    }
    Ok(())
}

fn ensure_upload_key_directory(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "upload signing key directory is not a regular directory",
        ));
    }
    #[cfg(unix)]
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

pub async fn api_cli_pair(server_url: &str, signing_key: &[u8]) -> io::Result<Value> {
    let device_name = match std::env::consts::OS {
        "macos" => "HackAI CLI (macOS)",
        "windows" => "HackAI CLI (Windows)",
        "linux" => "HackAI CLI (Linux)",
        _ => "HackAI CLI",
    };
    let client = user_api_client(Duration::from_secs(15))?;
    let resp = client
        .post(api_url(server_url, routes::PAIR)?)
        .header("x-hackai-device-name", device_name)
        .header(
            "x-hackai-upload-key",
            STANDARD.encode(parse_upload_key(signing_key)?.public_key().as_ref()),
        )
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    response_json_limited(resp, 65_536).await
}

pub async fn api_cli_enroll_upload_key(
    server_url: &str,
    token: &str,
    signing_key: &[u8],
) -> io::Result<()> {
    let key = parse_upload_key(signing_key).map_err(io::Error::other)?;
    let public_key = key.public_key();
    let response = user_api_client(Duration::from_secs(15))?
        .post(api_url(server_url, routes::UPLOAD_KEY)?)
        .bearer_auth(validate_api_key(token, false)?)
        .header("x-hackai-upload-key", STANDARD.encode(public_key.as_ref()))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|error| io::Error::other(format!("request failed: {error}")))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", response.status())));
    }
    Ok(())
}

pub async fn api_cli_pair_status(server_url: &str, device_code: &str) -> io::Result<Value> {
    send_pairing_status(
        server_url,
        json!({"device_code": device_code, "retryable_delivery": true}),
    )
    .await
}

pub async fn acknowledge_pairing(
    server_url: &str,
    device_code: &str,
    token: &str,
) -> io::Result<()> {
    let result = send_pairing_status(
        server_url,
        json!({
            "device_code": device_code,
            "received_token_sha256": sha256_hex(token),
        }),
    )
    .await?;
    if result["status"] != "consumed" {
        return Err(io::Error::other(
            "server did not acknowledge pairing completion",
        ));
    }
    Ok(())
}

async fn send_pairing_status(server_url: &str, body: Value) -> io::Result<Value> {
    let client = user_api_client(Duration::from_secs(15))?;
    let resp = client
        .post(api_url(server_url, routes::PAIR_STATUS)?)
        .json(&body)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        let kind = if status.is_server_error() || status.as_u16() == 429 {
            io::ErrorKind::Other
        } else {
            io::ErrorKind::InvalidData
        };
        return Err(io::Error::new(
            kind,
            format!("pairing status returned HTTP {status}"),
        ));
    }
    response_json_limited(resp, 65_536).await
}

pub async fn api_get_me(server_url: &str, token: &str) -> io::Result<Value> {
    validate_api_key(token, false)?;
    let client = user_api_client(Duration::from_secs(30))?;
    let resp = client
        .get(api_url(server_url, routes::ME)?)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    response_json_limited(resp, 262_144).await
}

async fn response_json_limited<T: DeserializeOwned>(
    response: reqwest::Response,
    limit: usize,
) -> io::Result<T> {
    let bytes = response_bytes_limited(response, limit).await?;
    serde_json::from_slice(&bytes).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid API JSON response: {error}"),
        )
    })
}

async fn response_bytes_limited(
    mut response: reqwest::Response,
    limit: usize,
) -> io::Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "API response exceeds size limit",
        ));
    }
    let mut bytes =
        Vec::with_capacity(response.content_length().unwrap_or(0).min(limit as u64) as usize);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| io::Error::other(format!("reading API response failed: {error}")))?
    {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "API response exceeds size limit",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn tokio_rt_blocking_response(
    response: reqwest::blocking::Response,
    limit: usize,
    label: &str,
) -> io::Result<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} response exceeds size limit"),
        ));
    }
    let mut bytes =
        Vec::with_capacity(response.content_length().unwrap_or(0).min(limit as u64) as usize);
    response
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io::Error::other(format!("reading {label} response failed: {error}")))?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} response exceeds size limit"),
        ));
    }
    Ok(bytes)
}

fn user_api_client(timeout: Duration) -> io::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(timeout)
        // Never forward bearer credentials or device codes across a redirect.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(io::Error::other)
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn http_errors_distinguish_rejections_from_retryable_failures() {
        for status in [400, 404, 405, 409, 410, 413, 415, 422] {
            assert_eq!(
                api_error_kind(
                    reqwest::StatusCode::from_u16(status)
                        .unwrap_or(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                ),
                io::ErrorKind::InvalidData
            );
        }
        for status in [401, 403] {
            assert_eq!(
                api_error_kind(
                    reqwest::StatusCode::from_u16(status)
                        .unwrap_or(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                ),
                io::ErrorKind::PermissionDenied
            );
        }
        for status in [408, 425, 429, 500, 502, 503, 504] {
            assert_eq!(
                api_error_kind(
                    reqwest::StatusCode::from_u16(status)
                        .unwrap_or(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                ),
                io::ErrorKind::Other
            );
        }
    }

    #[test]
    fn api_keys_reject_config_injection_and_header_controls() {
        assert!(matches!(
            validate_api_key(" token-123 ", false),
            Ok("token-123")
        ));
        assert!(matches!(validate_api_key("", true), Ok("")));
        assert!(validate_api_key("token\nserver_url=https://evil", false).is_err());
        assert!(validate_api_key("token\rvalue", false).is_err());
        assert!(validate_api_key("token value", false).is_err());
        assert!(validate_api_key(&"x".repeat(MAX_API_KEY_BYTES + 1), false).is_err());
    }

    #[test]
    fn home_account_key_wins_for_same_server_without_revoking_project_key() -> io::Result<()> {
        let project = LocalConfig {
            server_url: Some("https://hackai.example".to_owned()),
            api_key: Some("old-project-key".to_owned()),
        };
        let account = LocalConfig {
            server_url: Some("https://hackai.example/".to_owned()),
            api_key: Some("shared-account-key".to_owned()),
        };
        let merged = merge_account_config(project, account)?;
        assert_eq!(merged.api_key.as_deref(), Some("shared-account-key"));
        Ok(())
    }

    #[test]
    fn home_logout_marker_suppresses_project_key_without_revoking_it() -> io::Result<()> {
        let project = LocalConfig {
            server_url: Some("https://hackai.example".to_owned()),
            api_key: Some("still-valid-project-key".to_owned()),
        };
        let account = LocalConfig {
            server_url: Some("https://hackai.example".to_owned()),
            api_key: Some(String::new()),
        };
        let merged = merge_account_config(project, account)?;
        assert_eq!(merged.api_key.as_deref(), Some(""));
        Ok(())
    }

    #[test]
    fn account_key_does_not_replace_another_server_credential() -> io::Result<()> {
        let project = LocalConfig {
            server_url: Some("https://project.example".to_owned()),
            api_key: Some("project-key".to_owned()),
        };
        let account = LocalConfig {
            server_url: Some("https://account.example".to_owned()),
            api_key: Some("account-key".to_owned()),
        };
        let merged = merge_account_config(project, account)?;
        assert_eq!(merged.api_key.as_deref(), Some("project-key"));
        Ok(())
    }

    #[test]
    fn logout_targets_shared_signer_and_preserves_project_server_override() -> io::Result<()> {
        let local = LocalConfig::default();
        let account = LocalConfig {
            server_url: Some("https://accounts.example/".to_owned()),
            api_key: Some("shared-token".to_owned()),
        };
        let (marker_server, signer) = logout_values(&local, &account)?;
        assert_eq!(marker_server, "https://accounts.example");
        assert_eq!(
            signer,
            Some((
                "https://accounts.example".to_owned(),
                "shared-token".to_owned()
            ))
        );

        let project_local = LocalConfig {
            server_url: Some("https://project.example".to_owned()),
            api_key: None,
        };
        let (marker_server, signer) = logout_values(&project_local, &account)?;
        assert_eq!(marker_server, "https://project.example");
        assert_eq!(
            signer,
            Some((
                "https://accounts.example".to_owned(),
                "shared-token".to_owned()
            ))
        );
        Ok(())
    }

    #[test]
    fn writing_config_normalizes_url_and_rejects_newline_keys() -> io::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("hackai-config-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let result: io::Result<()> = (|| {
            write_local_api_key(&directory, "valid-token", "https://EXAMPLE.com///")?;
            let config = read_local_config(&directory)?;
            assert_eq!(config.api_key.as_deref(), Some("valid-token"));
            assert_eq!(config.server_url.as_deref(), Some("https://example.com"));
            assert!(
                write_local_api_key(&directory, "token\napi_key=attacker", "https://example.com")
                    .is_err()
            );
            Ok(())
        })();
        let _ = fs::remove_file(directory.join(".hackai.cfg"));
        let _ = fs::remove_file(directory.join(".gitignore"));
        let _ = fs::remove_dir(directory);
        result?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn config_reader_rejects_symlinks() -> io::Result<()> {
        use std::os::unix::fs::symlink;

        let directory =
            std::env::temp_dir().join(format!("hackai-config-link-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let target = directory.join("target.cfg");
        fs::write(&target, "api_key=must-not-be-read\n")?;
        symlink(&target, directory.join(".hackai.cfg"))?;
        let result = read_local_config(&directory);
        let _ = fs::remove_file(directory.join(".hackai.cfg"));
        let _ = fs::remove_file(target);
        let _ = fs::remove_dir(directory);
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn config_reader_restricts_group_or_world_readable_credentials() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let directory =
            std::env::temp_dir().join(format!("hackai-config-mode-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let path = directory.join(".hackai.cfg");
        fs::write(&path, "api_key=valid-token\n")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;

        let config = read_local_config(&directory)?;
        assert_eq!(config.api_key.as_deref(), Some("valid-token"));
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o077, 0);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn config_reader_rejects_hard_links_without_changing_target_permissions() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let directory = std::env::temp_dir().join(format!(
            "hackai-config-hardlink-test-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir(&directory)?;
        let target = directory.join("shared.cfg");
        let config_path = directory.join(".hackai.cfg");
        fs::write(&target, "api_key=valid-token\n")?;
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644))?;
        fs::hard_link(&target, &config_path)?;

        let error = read_local_config(&directory)
            .err()
            .ok_or_else(|| io::Error::other("hard-linked config unexpectedly accepted"))?;
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::metadata(&target)?.permissions().mode() & 0o777, 0o644);
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn oversized_episode_does_not_block_other_records() -> io::Result<()> {
        let payload: SyncPayload = serde_json::from_value(json!({
            "batch_id": "snapshot", "annotation_policy_sha256": "", "cli_release_sha256": "",
            "adapter_sha256": {}, "annotations": [],
            "episodes": [{"session":"too-large","trace":"x".repeat(2048)}, {"session":"fits"}],
            "prompt_metrics": [], "prompt_events": [{"index":1}], "harness_events": [],
        }))
        .map_err(io::Error::other)?;
        let (batches, deferred) = split_sync_payload(payload, 1024)?;
        assert_eq!(deferred, 1);
        assert_eq!(batches[0].episodes, vec![json!({"session":"fits"})]);
        assert_eq!(batches[0].prompt_events, vec![json!({"index":1})]);
        Ok(())
    }

    #[test]
    fn evidence_parts_have_unique_stable_bundle_ids() -> io::Result<()> {
        let bundle = json!({"bundle_id": "bundle-example", "events": [
            {"event_id": "a", "payload": "x".repeat(100)},
            {"event_id": "b", "payload": "y".repeat(100)}
        ]});
        let chunks = split_evidence_bundle(bundle.clone(), 260)?;
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0]["bundle_id"], "bundle-example-part-1");
        assert_eq!(chunks[1]["bundle_id"], "bundle-example-part-2");
        assert_eq!(chunks, split_evidence_bundle(bundle, 260)?);
        Ok(())
    }

    #[test]
    fn server_url_normalizes_trailing_slashes_and_rejects_credentials() -> io::Result<()> {
        assert_eq!(
            normalize_server_url("  https://EXAMPLE.com///  ")?,
            "https://example.com"
        );
        assert!(normalize_server_url("https://user:secret@example.com").is_err());
        assert!(normalize_server_url("https://example.com/?bad=yes").is_err());
        assert!(normalize_server_url("http://example.com").is_err());
        assert_eq!(
            normalize_server_url("http://127.0.0.1:3000///")?,
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            normalize_server_url("http://[::1]:3000")?,
            "http://[::1]:3000"
        );
        assert_eq!(
            api_url("https://example.com/base/", "/api/v1/me")?,
            "https://example.com/base/api/v1/me"
        );
        assert!(api_url("https://example.com", "/api/v1/../me").is_err());
        assert!(api_url("https://example.com", "/api/v1/me?x=1").is_err());
        Ok(())
    }

    #[test]
    fn explicit_environment_key_overrides_saved_key_for_selected_server() -> io::Result<()> {
        assert_eq!(
            select_api_key(
                "https://staging.example",
                Some("https://production.example"),
                Some("saved-production-key"),
                Some("staging-key"),
            )?,
            "staging-key"
        );
        Ok(())
    }

    #[test]
    fn upload_signature_binds_body_and_credential() -> io::Result<()> {
        use aws_lc_rs::signature::{ML_DSA_65, UnparsedPublicKey};

        let key = parse_upload_key(&generate_upload_key()?)?;
        let message = upload_message("example-token", "POST", routes::UPLOAD, b"example-body");
        let mut signature = vec![0; ML_DSA_65_SIGNING.signature_len()];
        let signature_length = key
            .sign(&message, &mut signature)
            .map_err(|_| io::Error::other("ML-DSA test signing failed"))?;
        signature.truncate(signature_length);
        let public_key = key.public_key();
        let public = UnparsedPublicKey::new(&ML_DSA_65, public_key.as_ref());
        assert!(
            public
                .verify(
                    &upload_message("example-token", "POST", routes::UPLOAD, b"example-body"),
                    signature.as_ref()
                )
                .is_ok()
        );
        assert!(
            public
                .verify(
                    &upload_message("other-token", "POST", routes::UPLOAD, b"example-body"),
                    signature.as_ref()
                )
                .is_err()
        );
        assert!(
            public
                .verify(
                    &upload_message("example-token", "POST", routes::UPLOAD, b"other-body"),
                    signature.as_ref()
                )
                .is_err()
        );
        assert!(
            public
                .verify(
                    &upload_message("example-token", "POST", routes::EVIDENCE, b"example-body"),
                    signature.as_ref()
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn signed_upload_requires_a_registered_local_signing_key() {
        let server = format!("https://{}.invalid", uuid::Uuid::new_v4());
        let token = uuid::Uuid::new_v4().to_string();
        let error = required_upload_key(&server, &token).err();
        assert!(error.is_some_and(|error| {
            error.kind() == io::ErrorKind::PermissionDenied
                && error.to_string().contains("hackai login")
        }));
    }

    #[cfg(unix)]
    #[test]
    fn upload_signing_key_rejects_hard_links() -> io::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("hackai-upload-key-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))?;
        let original = directory.join("original.pk8");
        let linked = directory.join("linked.pk8");
        fs::write(&original, generate_upload_key()?)?;
        fs::set_permissions(&original, fs::Permissions::from_mode(0o600))?;
        fs::hard_link(&original, &linked)?;

        let result = read_upload_key_file(&linked);
        fs::remove_dir_all(&directory)?;
        assert!(result.is_err_and(|error| {
            error.kind() == io::ErrorKind::PermissionDenied
                && error.to_string().contains("hard link")
        }));
        Ok(())
    }

    #[test]
    fn blank_saved_key_requires_login() {
        let result = select_api_key(
            "https://staging.example",
            Some("https://production.example"),
            Some(" "),
            None,
        );
        assert_eq!(
            result.err().map(|error| error.kind()),
            Some(io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn saved_key_is_scoped_to_its_server() -> io::Result<()> {
        assert_eq!(
            select_api_key(
                "https://production.example",
                Some("https://production.example/"),
                Some("saved-key"),
                None,
            )?,
            "saved-key"
        );
        assert_eq!(
            select_api_key(
                "https://staging.example",
                Some("https://production.example"),
                Some("saved-key"),
                None,
            )
            .err()
            .map(|error| error.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        Ok(())
    }

    #[test]
    fn multipart_retries_keep_all_hook_events_and_identical_batch_ids() -> io::Result<()> {
        let payload: SyncPayload = serde_json::from_value(json!({
            "batch_id": "snapshot",
            "annotation_policy_sha256": "",
            "cli_release_sha256": "",
            "adapter_sha256": {},
            "annotations": [],
            "episodes": [],
            "prompt_metrics": [],
            "prompt_events": (0..501).map(|index| json!({"index": index})).collect::<Vec<_>>(),
            "harness_events": vec![json!({"event": "post-tool"}); 501],
        }))
        .map_err(io::Error::other)?;
        let (batches, deferred) = split_sync_payload(payload.clone(), 1024)?;
        let (retry, retry_deferred) = split_sync_payload(payload, 1024)?;
        assert_eq!((deferred, retry_deferred), (0, 0));
        let ids: Vec<_> = batches.iter().map(|batch| &batch.batch_id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
        assert_eq!(
            ids,
            retry
                .iter()
                .map(|batch| &batch.batch_id)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            batches
                .iter()
                .map(|batch| batch.prompt_events.len())
                .sum::<usize>(),
            501
        );
        assert_eq!(
            batches
                .iter()
                .map(|batch| batch.harness_events.len())
                .sum::<usize>(),
            501
        );
        for batch in batches {
            assert!(serde_json::to_vec(&batch).map_err(io::Error::other)?.len() <= 1024);
        }
        Ok(())
    }

    #[test]
    fn transcript_turns_use_numeric_wire_codes() {
        let mut episodes = vec![json!({
            "session": "session-1",
            "transcript_turns": [{
                "event_id": "turn-one",
                "user_act": "steer",
                "act_confidence_permille": 500,
                "new_information": "high",
                "prompt_length_bucket": 2,
                "fullcaps": false,
                "answers_question": false,
                "agent_state": "edited_green",
                "verification": "green",
                "files_changed_bucket": 0,
                "tool_errors": 0
            }]
        })];
        compact_transcript_turns(&mut episodes);
        let turn = &episodes[0]["transcript_turns"][0];
        assert_eq!(turn["user_act"], json!(3));
        assert_eq!(turn["new_information"], json!(3));
        assert_eq!(turn["agent_state"], json!(4));
        assert_eq!(turn["verification"], json!(0));
        assert_eq!(turn["event_id"], json!("turn-one"));
    }

    #[test]
    fn prompt_features_stay_local_to_the_processor() {
        let event = strip_local_prompt_features(json!({
            "harness": "codex",
            "signals": {"all_caps": false},
            "prompt_features": {"char_len": 120, "has_code_fence": true}
        }));
        assert!(event.get("prompt_features").is_none());
        assert_eq!(event["signals"]["all_caps"], false);
    }
}

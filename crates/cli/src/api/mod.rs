// API client functions
use crate::git::{git_head_sha, git_remote_url};
use crate::state::{read_local_annotations, read_local_episodes};
use hackai_schema::routes;
use reqwest::blocking::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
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

/// Read the deliberately small, line-oriented `.hackai.cfg` format. Values
/// are never logged; users should keep this file out of version control.
pub fn read_local_config(root: &Path) -> io::Result<LocalConfig> {
    let path = root.join(".hackai.cfg");
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(LocalConfig::default()),
        Err(error) => return Err(error),
    };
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

/// Whether a non-empty API key is already configured locally or in the user's
/// shared config. An explicit empty project key records logout and blocks the
/// shared-config fallback, matching `resolve_credentials`.
pub fn has_configured_api_key(root: &Path) -> io::Result<bool> {
    if std::env::var("HACKAI_API_KEY")
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
    {
        return Ok(true);
    }
    let local = read_local_config(root)?;
    if let Some(key) = local.api_key {
        return Ok(!key.trim().is_empty());
    }
    let Some(home) = dirs::home_dir().filter(|home| home != root) else {
        return Ok(false);
    };
    Ok(read_local_config(&home)?
        .api_key
        .is_some_and(|key| !key.trim().is_empty()))
}

pub fn write_local_api_key(root: &Path, api_key: &str, server_url: &str) -> io::Result<()> {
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
    result?;
    if let Err(error) = crate::state::exclude_local_config(root) {
        eprintln!("Could not exclude .hackai.cfg from Git: {error}");
    }
    Ok(())
}

const DEFAULT_SERVER: &str = "https://hackai.crabby605.hackclub.app";

fn normalize_server_url(value: &str) -> io::Result<String> {
    let url = reqwest::Url::parse(value.trim()).map_err(io::Error::other)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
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
pub fn resolve_credentials(root: &Path) -> io::Result<(String, String)> {
    let mut config = read_local_config(root)?;
    if config.api_key.is_none()
        && let Some(home) = dirs::home_dir()
        && home != root
    {
        let fallback = read_local_config(&home)?;
        let fallback_url =
            normalize_server_url(fallback.server_url.as_deref().unwrap_or(DEFAULT_SERVER))?;
        if config.server_url.is_none() {
            config.server_url = fallback.server_url;
            config.api_key = fallback.api_key;
        } else if resolve_server_url(&config)? == fallback_url {
            config.api_key = fallback.api_key;
        }
    }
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
        return Ok(key.to_owned());
    }
    let saved_key = saved_key.map(str::trim).filter(|key| !key.is_empty());
    let saved_server = normalize_server_url(saved_server_url.unwrap_or(DEFAULT_SERVER))?;
    if saved_key.is_some() && saved_server != server_url {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "saved API key belongs to another server; check HACKAI_SERVER_URL and .hackai.cfg",
        ));
    }
    saved_key.map(str::to_owned).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no API key configured; check .hackai.cfg or HACKAI_API_KEY",
        )
    })
}

pub fn clear_local_api_key(root: &Path) -> io::Result<()> {
    let existing = read_local_config(root)?;
    // An empty project key records logout and prevents falling back to the home key.
    write_local_api_key(
        root,
        "",
        existing.server_url.as_deref().unwrap_or(DEFAULT_SERVER),
    )
}

pub fn api_request(
    server_url: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> io::Result<Value> {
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
    let client = Client::new();
    let method = reqwest::Method::from_bytes(method.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid HTTP method"))?;
    let method_label = method.as_str().to_owned();
    let mut request = client
        .request(method, format!("{server_url}{normalized}"))
        .bearer_auth(token)
        .timeout(Duration::from_secs(30));
    if let Some(body) = body {
        request = request.json(&body);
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
            401 => {
                " The server rejected this key. If it was rotated or revoked, update .hackai.cfg or run `hackai login`."
            }
            404 => " Check the server URL and whether its proxy routes this API path.",
            _ => "",
        };
        return Err(io::Error::other(format!(
            "{method_label} {server_url}{normalized} returned HTTP {status}: {detail}.{hint}{}",
            retry_after
                .filter(|_| status.as_u16() == 429)
                .map_or_else(String::new, |seconds| format!(" Try again in {seconds}s."))
        )));
    }
    Ok(value)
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

    let remote_url = git_remote_url(repo_root).unwrap_or_default();
    let head_sha = git_head_sha(repo_root).unwrap_or_default();
    let annotations = read_local_annotations(repo_root);
    let episodes = read_local_episodes(repo_root);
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

fn strip_local_prompt_features(mut event: Value) -> Value {
    if let Some(object) = event.as_object_mut() {
        object.remove("prompt_features");
    }
    event
}

fn sha256_hex(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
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

fn environment_class() -> String {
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
    Ok(format!("{:x}", Sha256::digest(fs::read(executable)?)))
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
        fs::read(repo_root.join(relative))
            .ok()
            .map(|bytes| (harness.to_owned(), format!("{:x}", Sha256::digest(bytes))))
    })
    .collect()
}

pub(crate) fn read_prompt_metrics(repo_root: &Path) -> Vec<Value> {
    let path = crate::state::state_dir(repo_root).join("prompt-events.jsonl");
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut days: BTreeMap<u64, (u64, u64, u64)> = BTreeMap::new();
    for line in content.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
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
    let bytes = fs::read(path)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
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
                chunk["batch_id"] = json!(format!("{:x}", hash.finalize()));
            }
            serde_json::from_value(chunk).map_err(io::Error::other)
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok((batches, deferred))
}

fn send_sync_batch(server_url: &str, token: &str, payload: &SyncPayload) -> io::Result<Value> {
    let request = serde_json::to_value(payload).map_err(io::Error::other)?;
    let body = api_request(server_url, token, "POST", routes::UPLOAD, Some(request))?;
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
        let response = api_request(server_url, token, "POST", routes::EVIDENCE, Some(batch))?;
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
    let response = Client::new()
        .get(format!("{server_url}{}", routes::POLICY))
        .timeout(Duration::from_secs(15))
        .send()
        .map_err(|error| io::Error::other(format!("policy request failed: {error}")))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!(
            "policy request failed: HTTP {}",
            response.status()
        )));
    }
    response
        .text()
        .map_err(|error| io::Error::other(format!("invalid policy response: {error}")))
}

pub async fn api_get_projects(server_url: &str, token: &str) -> io::Result<Vec<Value>> {
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{server_url}/api/v1/projects"))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| io::Error::other(format!("invalid JSON: {e}")))?;
    Ok(body.as_array().cloned().unwrap_or_default())
}

pub async fn api_delete_project(server_url: &str, token: &str, project_id: &str) -> io::Result<()> {
    let client = reqwest::Client::new();
    let resp = client
        .delete(format!("{server_url}/api/v1/projects/{project_id}"))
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
    source_id: &str,
    target_id: &str,
) -> io::Result<Value> {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{server_url}/api/v1/projects/merge"))
        .bearer_auth(token)
        .json(&json!({ "source_project_id": source_id, "target_project_id": target_id }))
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    resp.json()
        .await
        .map_err(|e| io::Error::other(format!("invalid JSON: {e}")))
}

pub async fn api_cli_pair(server_url: &str) -> io::Result<Value> {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{server_url}{}", routes::PAIR))
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    resp.json()
        .await
        .map_err(|e| io::Error::other(format!("invalid JSON: {e}")))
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
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(io::Error::other)?;
    let resp = client
        .post(format!("{server_url}{}", routes::PAIR_STATUS))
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
    resp.json().await.map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid pairing response: {e}"),
        )
    })
}

pub async fn api_get_me(server_url: &str, token: &str) -> io::Result<Value> {
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{server_url}{}", routes::ME))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| io::Error::other(format!("request failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(io::Error::other(format!("HTTP {}", resp.status())));
    }
    resp.json()
        .await
        .map_err(|e| io::Error::other(format!("invalid JSON: {e}")))
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use std::collections::HashSet;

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

//! `hackai update`: self-update from GitHub releases.
//!
//! Only binaries installed by the release installer (marked with an adjacent
//! `hackai.release` file) are eligible, so development binaries built from
//! source are never replaced automatically. Update failures are explicit for
//! `hackai update`; background automatic checks are nonfatal.

use aws_lc_rs::signature::{ML_DSA_65, UnparsedPublicKey};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use dialoguer::Confirm;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{IsTerminal, Read, Write};
use std::{
    fs, io,
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const API: &str = "https://api.github.com/repos/crabby605/hackai";
const MAX_DOWNLOAD_BYTES: u64 = 50_000_000; // 50 MB
const REQUEST_TIMEOUT_SECS: u64 = 60;
const UPDATE_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// Timestamp of the last background update check (24h gating).
const UPDATE_STAMP: &str = ".hackai-update-stamp";
/// Release tag the background worker last showed a notice for.
const UPDATE_NOTICE: &str = ".hackai-update-notice";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Deserialize, Serialize)]
struct ReleaseManifest {
    schema_version: u32,
    repository: String,
    tag: String,
    commit: String,
    artifacts: Vec<ManifestArtifact>,
}

#[derive(Deserialize, Serialize)]
struct ManifestArtifact {
    name: String,
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct ManifestSignature {
    algorithm: String,
    manifest_sha256: String,
    key_id: String,
    signature_base64url: String,
}

#[derive(Deserialize)]
struct PinnedPublicKey {
    kty: String,
    alg: String,
    #[serde(rename = "pub")]
    pub_: String,
    key_ops: Vec<String>,
}

// This key is injected by the release workflow from the signer before the
// binary is built. Ordinary source builds intentionally cannot self-update.
const RELEASE_PUBLIC_KEY_JWK: Option<&str> = option_env!("HACKAI_RELEASE_PUBLIC_KEY_JWK");

pub struct UpdateInfo {
    pub tag_name: String,
    pub download_url: String,
    asset_name: String,
    asset_size: u64,
}

pub fn cmd_update(yes: bool) -> io::Result<()> {
    if std::env::var_os("HACKAI_NO_UPDATE_CHECK").is_some() {
        println!("Update checks are disabled via HACKAI_NO_UPDATE_CHECK=1.");
        return Ok(());
    }
    if !is_release_installed() {
        println!("This hackai binary was not installed by the release installer, so it");
        println!("cannot be updated automatically (no release marker next to the executable).");
        return Ok(());
    }
    let current = env!("CARGO_PKG_VERSION");
    let Some(info) = check_for_update()? else {
        println!("hackai is up to date ({current}).");
        return Ok(());
    };
    println!(
        "A newer hackai release is available: {current} → {}.",
        info.tag_name
    );

    let proceed = if yes {
        true
    } else if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        Confirm::new()
            .with_prompt("Download and install this update?")
            .default(false)
            .interact()
            .map_err(io::Error::other)?
    } else {
        println!("Refusing to prompt in a non-interactive session; rerun with --yes to update.");
        return Ok(());
    };

    if proceed {
        perform_update(&info)?;
        report_update_success(&info.tag_name);
    } else {
        println!("Update skipped.");
    }
    Ok(())
}

/// Report whether a newer release exists. Works for source builds too.
pub fn cmd_check() -> io::Result<()> {
    let current = env!("CARGO_PKG_VERSION");
    match check_for_update()? {
        Some(info) => println!(
            "A newer hackai release is available: {current} → {}. Run `hackai update` to install it.",
            info.tag_name
        ),
        None => println!("hackai is up to date ({current})."),
    }
    Ok(())
}

/// Update check for the background worker, which has no terminal to ask in.
/// Shows one desktop notice per release and never installs anything.
pub fn notify_about_update() -> io::Result<()> {
    if std::env::var_os("HACKAI_NO_UPDATE_CHECK").is_some() || !is_release_installed() {
        return Ok(());
    }
    let Some(info) = check_for_update()? else {
        return Ok(());
    };
    let Some(path) = stamp_path().map(|path| path.with_file_name(UPDATE_NOTICE)) else {
        return Ok(());
    };
    if crate::state::read_regular_file_limited(&path, 64, "update notice")
        .is_ok_and(|tag| tag == info.tag_name.as_bytes())
    {
        return Ok(());
    }
    write_update_stamp(&path, info.tag_name.as_bytes())?;
    // The tag passed `valid_release_tag`, so it cannot break out of the script.
    let message = format!("HackAI {} is available. Run: hackai update", info.tag_name);
    println!("{message}");
    let mut notice = if cfg!(target_os = "macos") {
        let mut command = std::process::Command::new("osascript");
        command.args([
            "-e",
            &format!("display notification \"{message}\" with title \"HackAI\""),
        ]);
        command
    } else {
        let mut command = std::process::Command::new("notify-send");
        command.args(["HackAI", &message]);
        command
    };
    // ponytail: no Windows toast; Windows users get the terminal prompt.
    if !cfg!(windows) {
        let _ = notice.output();
    }
    Ok(())
}

/// Background update check for interactive invocations. Nonfatal: all errors
/// are swallowed by the caller. Gated to once per 24 hours via a stamp file.
pub fn background_check() -> io::Result<()> {
    if std::env::var_os("HACKAI_NO_UPDATE_CHECK").is_some() {
        return Ok(());
    }
    // A background process can inherit a terminal-like stdout while having no
    // usable stdin. Require both before presenting a confirmation prompt.
    if !std::io::stdin().is_terminal()
        || !std::io::stdout().is_terminal()
        || !is_release_installed()
    {
        return Ok(());
    }
    if !update_due() {
        return Ok(());
    }
    let result = (|| {
        if let Some(info) = check_for_update()? {
            println!(
                "A newer hackai release is available: {} → {}.",
                env!("CARGO_PKG_VERSION"),
                info.tag_name
            );
            if Confirm::new()
                .with_prompt("Download and install this update?")
                .default(false)
                .interact()
                .map_err(io::Error::other)?
            {
                perform_update(&info)?;
                report_update_success(&info.tag_name);
            } else {
                println!("Update skipped.");
            }
        }
        record_update_check();
        Ok::<(), io::Error>(())
    })();
    if let Err(error) = result {
        eprintln!("hackai update check failed: {error}");
    }
    Ok(())
}

fn update_due() -> bool {
    let Some(path) = stamp_path() else {
        return false;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| io::Error::other("clock went backwards"))
        .unwrap_or_default()
        .as_secs();
    let last = crate::state::read_regular_file_limited(&path, 32, "update timestamp")
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    now.saturating_sub(last) >= UPDATE_INTERVAL_SECS
}

fn record_update_check() {
    let Some(path) = stamp_path() else {
        return;
    };
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return;
    };
    let _ = write_update_stamp(&path, now.as_secs().to_string().as_bytes());
}

fn write_update_stamp(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "update timestamp must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "update timestamp has no parent",
        )
    })?;
    let temporary = parent.join(format!(".hackai-update-stamp-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    if let Err(error) = crate::state::replace_file(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn stamp_path() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(UPDATE_STAMP)))
}

/// Adjacent marker written by the release installer, named after the executable
/// (e.g. `hackai.release` on Unix, `hackai.exe.release` on Windows) so the
/// marker name matches whatever the installer actually produced per platform.
fn release_marker_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let name = exe.file_name()?;
    Some(dir.join(format!("{}.release", name.to_string_lossy())))
}

fn is_release_installed() -> bool {
    release_marker_path().map(|p| p.exists()).unwrap_or(false)
}

/// Fetch the latest stable release (prereleases are excluded by GitHub's
/// `releases/latest` endpoint).
fn fetch_latest_release() -> io::Result<Release> {
    let client = Client::builder()
        .redirect(release_redirect_policy())
        .build()
        .map_err(io::Error::other)?;
    let response = client
        .get(format!("{API}/releases/latest"))
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .header("User-Agent", "hackai-update")
        .send()
        .map_err(|error| io::Error::other(format!("failed to query GitHub releases: {error}")))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!(
            "GitHub API returned HTTP {}",
            response.status()
        )));
    }
    let bytes = read_capped(response, 2_000_000, "GitHub release metadata")?;
    serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::other(format!("invalid release response: {error}")))
}

/// Select the release asset matching the current platform.
fn select_asset<'a>(release: &'a Release, platform: &str) -> io::Result<&'a Asset> {
    release
        .assets
        .iter()
        .find(|asset| asset.name == platform)
        .ok_or_else(|| io::Error::other(format!("no release asset for platform {platform}")))
}

/// The raw binary asset name published by CI for this platform.
fn platform_tag() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("hackai-linux-x86_64"),
        ("linux", "aarch64") => Some("hackai-linux-aarch64"),
        ("macos", "x86_64") => Some("hackai-macos-x86_64"),
        ("macos", "aarch64") => Some("hackai-macos-aarch64"),
        ("windows", "x86_64") => Some("hackai-windows-x86_64.exe"),
        _ => None,
    }
}

/// Check whether a newer release exists, returning its metadata without
/// downloading the binary.
pub fn check_for_update() -> io::Result<Option<UpdateInfo>> {
    let release = fetch_latest_release()?;
    if release.prerelease {
        return Ok(None);
    }
    if !valid_release_tag(&release.tag_name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "GitHub returned an invalid HackAI release tag",
        ));
    }
    let current = env!("CARGO_PKG_VERSION");
    if !is_newer(&release.tag_name, current) {
        return Ok(None);
    }
    let platform = platform_tag()
        .ok_or_else(|| io::Error::other("this platform is not supported for self-update"))?;
    let asset = select_asset(&release, platform)?;
    if asset.size > MAX_DOWNLOAD_BYTES {
        return Err(io::Error::other("release asset exceeds size limit"));
    }
    validate_download_url(&asset.browser_download_url, &release.tag_name, platform)?;
    Ok(Some(UpdateInfo {
        tag_name: release.tag_name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_name: platform.to_owned(),
        asset_size: asset.size,
    }))
}

fn valid_release_tag(tag: &str) -> bool {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    let mut parts = version.splitn(2, '-');
    let core = parts.next().unwrap_or_default();
    let core_parts: Vec<_> = core.split('.').collect();
    let valid_core = core_parts.len() == 3
        && core_parts.iter().all(|part| {
            !part.is_empty()
                && (part.len() == 1 || !part.starts_with('0'))
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u32>().is_ok()
        });
    let valid_prerelease = parts.next().is_none_or(|suffix| {
        !suffix.is_empty()
            && suffix.split('.').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                    && (!part.bytes().all(|byte| byte.is_ascii_digit())
                        || part.len() == 1
                        || !part.starts_with('0'))
            })
    });
    valid_core && valid_prerelease
}

fn validate_download_url(url: &str, tag: &str, asset: &str) -> io::Result<()> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid release asset URL"))?;
    let expected_path = format!("/crabby605/hackai/releases/download/{tag}/{asset}");
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || parsed.path() != expected_path
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "release asset URL does not match the expected HackAI GitHub release",
        ));
    }
    Ok(())
}

/// Verify the detached release signature and artifact digest before replacing
/// the running executable.
pub fn perform_update(info: &UpdateInfo) -> io::Result<()> {
    if !valid_release_tag(&info.tag_name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid update release tag",
        ));
    }
    validate_download_url(&info.download_url, &info.tag_name, &info.asset_name)?;
    let pinned_key = RELEASE_PUBLIC_KEY_JWK.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "this build has no pinned release verification key; install an official release build",
        )
    })?;
    let client = Client::builder()
        .redirect(release_redirect_policy())
        .build()
        .map_err(io::Error::other)?;
    let base_url = format!(
        "https://github.com/crabby605/hackai/releases/download/{}",
        info.tag_name
    );
    let manifest_bytes = download_metadata(
        &client,
        &format!("{base_url}/hackai-release-manifest.json"),
        2_000_000,
    )?;
    let signature_bytes = download_metadata(
        &client,
        &format!("{base_url}/hackai-release-signature.json"),
        32_000,
    )?;
    let bytes = download_bytes(&client, &info.download_url)?;
    if bytes.len() as u64 != info.asset_size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "downloaded release asset size differs from GitHub release metadata",
        ));
    }
    verify_release_artifact(
        pinned_key,
        &manifest_bytes,
        &signature_bytes,
        &info.tag_name,
        &info.asset_name,
        &bytes,
    )?;
    replace_executable(&bytes)
}

fn release_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("release download exceeded the redirect limit");
        }
        if trusted_release_redirect_url(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("refusing release redirect to an untrusted URL")
        }
    })
}

fn trusted_release_redirect_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port_or_known_default() == Some(443)
        && matches!(
            url.host_str(),
            Some(
                "api.github.com"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

fn download_metadata(client: &Client, url: &str, limit: usize) -> io::Result<Vec<u8>> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .header("User-Agent", "hackai-update")
        .send()
        .map_err(|error| io::Error::other(format!("release metadata download failed: {error}")))?;
    if !response.status().is_success() {
        return Err(io::Error::other(format!(
            "release metadata request returned HTTP {}",
            response.status()
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "release metadata exceeds size limit",
        ));
    }
    read_capped(response, limit, "release metadata")
}

fn verify_release_artifact(
    pinned_key_jwk: &str,
    manifest_bytes: &[u8],
    signature_bytes: &[u8],
    expected_tag: &str,
    expected_asset: &str,
    asset_bytes: &[u8],
) -> io::Result<()> {
    let mut manifest: ReleaseManifest = serde_json::from_slice(manifest_bytes)
        .map_err(|_| invalid_release("manifest JSON is malformed"))?;
    let signature: ManifestSignature = serde_json::from_slice(signature_bytes)
        .map_err(|_| invalid_release("signature JSON is malformed"))?;
    if manifest.schema_version != 1
        || manifest.repository != "crabby605/hackai"
        || manifest.tag != expected_tag
        || !valid_release_tag(&manifest.tag)
        || !is_lower_hex(&manifest.commit, 40)
        || manifest.artifacts.is_empty()
        || manifest.artifacts.len() > 100
    {
        return Err(invalid_release("manifest identity or schema is invalid"));
    }
    manifest
        .artifacts
        .sort_by(|left, right| left.name.cmp(&right.name));
    let mut names = std::collections::HashSet::new();
    for artifact in &manifest.artifacts {
        if !valid_artifact_name(&artifact.name)
            || !names.insert(artifact.name.as_str())
            || !is_lower_hex(&artifact.sha256, 64)
            || artifact.size > 9_007_199_254_740_991
        {
            return Err(invalid_release(
                "manifest contains an invalid artifact record",
            ));
        }
    }
    let canonical = serde_json::to_vec(&manifest).map_err(io::Error::other)?;
    let digest = hex::encode(Sha256::digest(&canonical));
    let public_key: PinnedPublicKey = serde_json::from_str(pinned_key_jwk)
        .map_err(|_| invalid_release("embedded release public key is malformed"))?;
    if public_key.kty != "AKP"
        || public_key.alg != "ML-DSA-65"
        || !public_key.key_ops.iter().any(|op| op == "verify")
    {
        return Err(invalid_release(
            "embedded release public key is unsupported",
        ));
    }
    let public_key_bytes = URL_SAFE_NO_PAD
        .decode(&public_key.pub_)
        .map_err(|_| invalid_release("embedded release public key encoding is invalid"))?;
    if public_key_bytes.len() != 1952
        || signature.algorithm != "ML-DSA-65"
        || signature.manifest_sha256 != digest
        || signature.key_id != hex::encode(Sha256::digest(&public_key_bytes))
    {
        return Err(invalid_release("release signature identity does not match"));
    }
    let signature_bytes = URL_SAFE_NO_PAD
        .decode(&signature.signature_base64url)
        .map_err(|_| invalid_release("release signature encoding is invalid"))?;
    if signature_bytes.len() != 3309
        || UnparsedPublicKey::new(&ML_DSA_65, public_key_bytes)
            .verify(&canonical, &signature_bytes)
            .is_err()
    {
        return Err(invalid_release("release signature verification failed"));
    }
    let artifact = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.name == expected_asset)
        .ok_or_else(|| invalid_release("signed manifest does not list this platform binary"))?;
    if artifact.size != asset_bytes.len() as u64
        || artifact.sha256 != hex::encode(Sha256::digest(asset_bytes))
    {
        return Err(invalid_release(
            "downloaded binary does not match signed manifest",
        ));
    }
    Ok(())
}

fn invalid_release(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn is_lower_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_artifact_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._+-".contains(&byte))
}

fn download_bytes(client: &Client, url: &str) -> io::Result<Vec<u8>> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .header("User-Agent", "hackai-update")
        .send()
        .map_err(|error| io::Error::other(format!("download failed: {error}")))?;
    if let Some(length) = response.content_length()
        && length > MAX_DOWNLOAD_BYTES
    {
        return Err(io::Error::other("download exceeds size cap"));
    }
    read_capped(response, MAX_DOWNLOAD_BYTES as usize, "release asset")
}

fn read_capped(
    response: reqwest::blocking::Response,
    limit: usize,
    label: &str,
) -> io::Result<Vec<u8>> {
    let mut bytes =
        Vec::with_capacity(response.content_length().unwrap_or(0).min(limit as u64) as usize);
    response
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| io::Error::other(format!("reading {label} failed: {error}")))?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{label} exceeds size limit"),
        ));
    }
    Ok(bytes)
}

fn is_newer(latest: &str, current: &str) -> bool {
    let Some((latest_core, latest_pre)) = parse_version_parts(latest) else {
        return false;
    };
    let Some((current_core, current_pre)) = parse_version_parts(current) else {
        return false;
    };
    match latest_core.cmp(&current_core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (latest_pre, current_pre) {
            (None, Some(_)) => true,
            (Some(_), None) | (None, None) => false,
            (Some(latest), Some(current)) => compare_prerelease(&latest, &current).is_gt(),
        },
    }
}

fn parse_version_parts(version: &str) -> Option<(Vec<u32>, Option<Vec<&str>>)> {
    let version = version.strip_prefix('v').unwrap_or(version);
    if !valid_release_tag(version) {
        return None;
    }
    let (core, prerelease) = version
        .split_once('-')
        .map_or((version, None), |(a, b)| (a, Some(b)));
    Some((
        core.split('.')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?,
        prerelease.map(|value| value.split('.').collect()),
    ))
}

fn compare_prerelease(left: &[&str], right: &[&str]) -> std::cmp::Ordering {
    for (left, right) in left.iter().zip(right) {
        let left_numeric = left.bytes().all(|byte| byte.is_ascii_digit());
        let right_numeric = right.bytes().all(|byte| byte.is_ascii_digit());
        let ordering = match (left_numeric, right_numeric) {
            (true, true) => left.len().cmp(&right.len()).then_with(|| left.cmp(right)),
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (false, false) => left.cmp(right),
        };
        if !ordering.is_eq() {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

/// Replace the executable atomically on Unix, where renaming a running inode is allowed.
#[cfg(not(windows))]
fn replace_executable(new_bytes: &[u8]) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "executable has no directory")
    })?;
    let file_name = exe
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "executable has no name"))?;
    let file_name = file_name.to_string_lossy();

    let temp_path = dir.join(format!(".hackai-update-tmp-{}", uuid::Uuid::new_v4()));
    // Keep rollback state under a unique sibling name. A fixed `.old` path
    // could overwrite or delete a file that belongs to the user.
    let old_path = dir.join(format!(".{file_name}.old-{}", uuid::Uuid::new_v4()));

    // Stage the new binary in the same directory so the rename stays on one
    // filesystem (required for atomic rename on Unix).
    let mut staged = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)?;
    if let Err(error) = staged.write_all(new_bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    drop(staged);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&temp_path)?.permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&temp_path, perms)?;
    }

    fs::rename(&exe, &old_path)?;
    if let Err(error) = fs::rename(&temp_path, &exe) {
        return match fs::rename(&old_path, &exe) {
            Ok(()) => {
                let _ = fs::remove_file(&temp_path);
                Err(error)
            }
            Err(rollback) => Err(io::Error::other(format!(
                "could not install update: {error}; could not restore previous binary: {rollback}; previous binary is at {} and staged update is at {}",
                old_path.display(),
                temp_path.display()
            ))),
        };
    }
    let _ = fs::remove_file(&old_path);
    Ok(())
}

/// Windows locks a running executable. Stage beside it and let PowerShell swap
/// the file after this process exits instead of pretending a live rename works.
#[cfg(windows)]
fn replace_executable(new_bytes: &[u8]) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let dir = exe.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "executable has no directory")
    })?;
    let temp = dir.join(format!(".hackai-update-next-{}.exe", uuid::Uuid::new_v4()));
    let mut staged = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    if let Err(error) = staged.write_all(new_bytes) {
        let _ = fs::remove_file(&temp);
        return Err(error);
    }
    drop(staged);
    let quote = |path: &std::path::Path| path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Wait-Process -Id {}; Move-Item -LiteralPath '{}' -Destination '{}' -Force",
        std::process::id(),
        quote(&temp),
        quote(&exe)
    );
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .spawn()
        .map_err(|error| io::Error::other(format!("could not schedule Windows update: {error}")))?;
    Ok(())
}

#[cfg(not(windows))]
fn report_update_success(tag: &str) {
    println!("hackai updated to {tag}.");
}

#[cfg(windows)]
fn report_update_success(tag: &str) {
    println!("hackai {tag} downloaded; the update will complete after this command exits.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{KeyPair, ML_DSA_65_SIGNING, PqdsaKeyPair};

    #[test]
    fn release_tags_are_strict_semver() {
        assert!(valid_release_tag("v0.4.5"));
        assert!(valid_release_tag("0.4.5-rc.1"));
        assert!(!valid_release_tag("v0.4"));
        assert!(!valid_release_tag("v0.4.5/other"));
        assert!(!valid_release_tag("v0.4.5-"));
        assert!(!valid_release_tag("v00.4.5"));
        assert!(!valid_release_tag("v999999999999999999.4.5"));
    }

    #[test]
    fn updater_rejects_unexpected_asset_urls() {
        assert!(
            validate_download_url(
                "https://github.com/crabby605/hackai/releases/download/v0.4.5/hackai-linux-x86_64",
                "v0.4.5",
                "hackai-linux-x86_64",
            )
            .is_ok()
        );
        assert!(
            validate_download_url(
                "https://example.com/hackai-linux-x86_64",
                "v0.4.5",
                "hackai-linux-x86_64",
            )
            .is_err()
        );
        assert!(
            validate_download_url(
                "https://github.com/crabby605/hackai/releases/download/v0.4.5/other",
                "v0.4.5",
                "hackai-linux-x86_64",
            )
            .is_err()
        );
    }

    #[test]
    fn updater_redirects_stay_on_trusted_https_hosts() {
        for host in [
            "https://api.github.com/releases/latest",
            "https://github.com/crabby605/hackai/releases/download/v0.4.5/asset",
            "https://release-assets.githubusercontent.com/asset",
            "https://objects.githubusercontent.com/asset",
        ] {
            let url = reqwest::Url::parse(host);
            assert!(url.is_ok_and(|url| trusted_release_redirect_url(&url)));
        }
        for host in [
            "http://github.com/releases/latest",
            "https://github.com.example/releases/latest",
            "https://example.com/asset",
            "https://user@github.com/asset",
            "https://github.com:8443/asset",
            "https://release-assets.githubusercontent.com:444/asset",
            "http://127.0.0.1/asset",
        ] {
            let url = reqwest::Url::parse(host);
            assert!(url.is_ok_and(|url| !trusted_release_redirect_url(&url)));
        }
    }

    #[test]
    fn parse_version_parts_handles_prefix_and_prerelease() {
        assert_eq!(
            parse_version_parts("v1.0.0-rc1"),
            Some((vec![1, 0, 0], Some(vec!["rc1"])))
        );
        assert_eq!(
            parse_version_parts("0.2.0-beta.2"),
            Some((vec![0, 2, 0], Some(vec!["beta", "2"])))
        );
    }

    #[test]
    fn is_newer_detects_major_minor_patch() {
        assert!(is_newer("v1.0.0", "0.1.0"));
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.1", "0.1.0"));
    }

    #[test]
    fn is_newer_is_false_when_equal_or_older() {
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
        assert!(!is_newer("v0.1.0", "1.0.0"));
    }

    #[test]
    fn prerelease_ordering_matches_semver() {
        assert!(is_newer("v1.0.0", "v1.0.0-rc.2"));
        assert!(is_newer("v1.0.0-rc.3", "v1.0.0-rc.2"));
        assert!(!is_newer("v1.0.0-rc.2", "v1.0.0-rc.10"));
        assert!(is_newer(
            "v1.0.0-rc.999999999999999999999999999999999999",
            "v1.0.0-rc.10"
        ));
        assert!(!is_newer("v1.0.0-rc.2", "v1.0.0"));
        assert!(is_newer("v1.0.1-rc.1", "v1.0.0"));
    }

    #[test]
    fn release_artifact_requires_a_valid_mldsa_signature_and_exact_digest() {
        let generated = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING);
        assert!(generated.is_ok(), "ML-DSA test key generation failed");
        let Ok(key_pair) = generated else { return };
        let artifact_bytes = b"trusted test binary";
        let manifest = ReleaseManifest {
            schema_version: 1,
            repository: "crabby605/hackai".into(),
            tag: "v1.2.3".into(),
            commit: "a".repeat(40),
            artifacts: vec![ManifestArtifact {
                name: "hackai-linux-x86_64".into(),
                sha256: hex::encode(Sha256::digest(artifact_bytes)),
                size: artifact_bytes.len() as u64,
            }],
        };
        let canonical_result = serde_json::to_vec(&manifest);
        assert!(
            canonical_result.is_ok(),
            "test manifest serialization failed"
        );
        let Ok(canonical) = canonical_result else {
            return;
        };
        let digest = hex::encode(Sha256::digest(&canonical));
        let public_key = key_pair.public_key().as_ref();
        let pinned_key = serde_json::json!({
            "kty": "AKP",
            "alg": "ML-DSA-65",
            "pub": URL_SAFE_NO_PAD.encode(public_key),
            "key_ops": ["verify"]
        });
        let mut signature = vec![0; ML_DSA_65_SIGNING.signature_len()];
        let signed = key_pair.sign(&canonical, &mut signature);
        assert!(signed.is_ok(), "ML-DSA test signing failed");
        let Ok(signed_len) = signed else { return };
        signature.truncate(signed_len);
        let detached = serde_json::json!({
            "algorithm": "ML-DSA-65",
            "manifest_sha256": digest,
            "key_id": hex::encode(Sha256::digest(public_key)),
            "signature_base64url": URL_SAFE_NO_PAD.encode(&signature)
        });
        let manifest_bytes_result = serde_json::to_vec(&manifest);
        let signature_bytes_result = serde_json::to_vec(&detached);
        assert!(manifest_bytes_result.is_ok() && signature_bytes_result.is_ok());
        let (Ok(manifest_bytes), Ok(signature_bytes)) =
            (manifest_bytes_result, signature_bytes_result)
        else {
            return;
        };
        let pinned_key = pinned_key.to_string();
        assert!(
            verify_release_artifact(
                &pinned_key,
                &manifest_bytes,
                &signature_bytes,
                "v1.2.3",
                "hackai-linux-x86_64",
                artifact_bytes,
            )
            .is_ok()
        );
        assert!(
            verify_release_artifact(
                &pinned_key,
                &manifest_bytes,
                &signature_bytes,
                "v1.2.3",
                "hackai-linux-x86_64",
                b"tampered binary",
            )
            .is_err()
        );
        assert!(
            verify_release_artifact(
                &pinned_key,
                &manifest_bytes,
                &signature_bytes,
                "v1.2.4",
                "hackai-linux-x86_64",
                artifact_bytes,
            )
            .is_err()
        );
    }

    #[test]
    fn platform_tag_maps_known_targets() {
        // Can't easily change consts::OS/ARCH in a test; just confirm the
        // function returns a known-good value on this host.
        let tag = platform_tag();
        assert!(tag.is_some() || matches!(std::env::consts::OS, "windows"));
        if let Some(tag) = tag {
            assert!(!tag.is_empty());
        }
    }

    #[test]
    fn select_asset_picks_matching_platform() {
        let release = Release {
            tag_name: "v0.2.0".into(),
            prerelease: false,
            assets: vec![
                Asset {
                    name: "hackai-linux-x86_64".into(),
                    browser_download_url: "https://example.com/a".into(),
                    size: 100,
                },
                Asset {
                    name: "hackai-macos-x86_64".into(),
                    browser_download_url: "https://example.com/b".into(),
                    size: 100,
                },
            ],
        };
        let asset = match select_asset(&release, "hackai-linux-x86_64") {
            Ok(a) => a,
            Err(_) => return,
        };
        assert_eq!(asset.name, "hackai-linux-x86_64");
        assert!(select_asset(&release, "hackai-windows-x86_64.exe").is_err());
    }

    #[test]
    fn update_stamp_is_written_atomically() -> io::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("hackai-update-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let path = directory.join("stamp");
        write_update_stamp(&path, b"123")?;
        assert_eq!(
            crate::state::read_regular_file_limited(&path, 32, "test stamp")?,
            b"123"
        );
        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn update_stamp_refuses_symlink_targets() -> io::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("hackai-update-link-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory)?;
        let target = directory.join("target");
        let path = directory.join("stamp");
        fs::write(&target, b"preserve")?;
        std::os::unix::fs::symlink(&target, &path)?;
        assert!(write_update_stamp(&path, b"123").is_err());
        assert_eq!(fs::read(target)?, b"preserve");
        fs::remove_dir_all(directory)?;
        Ok(())
    }
}

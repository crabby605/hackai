// Local state management: paths, config, queue, audit
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

pub fn root(input: &Path) -> io::Result<PathBuf> {
    let start = input.canonicalize()?;
    let start = if start.is_file() {
        start.parent().map(Path::to_path_buf).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "input has no parent directory")
        })?
    } else {
        start
    };
    let home = dirs::home_dir().and_then(|path| path.canonicalize().ok());
    Ok(start
        .ancestors()
        // A new folder must not inherit tracking from the entire home directory.
        .take_while(|path| *path == start || home.as_deref() != Some(*path))
        .find(|p| p.join(".git").exists() || is_tracked(p))
        .map(Path::to_path_buf)
        // Non-Git directories are first-class projects too. Git contributes
        // optional evidence and submission-gate data when it is available.
        .unwrap_or(start))
}

/// Resolve a folder being explicitly enrolled. Git checkouts stay grouped at
/// their repository root; standalone folders are independent projects even
/// when they are nested inside another tracked standalone folder.
pub fn tracking_root(input: &Path) -> io::Result<PathBuf> {
    let start = input.canonicalize()?;
    let start = if start.is_file() {
        start.parent().map(Path::to_path_buf).ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "input has no parent directory")
        })?
    } else {
        start
    };
    let home = dirs::home_dir().and_then(|path| path.canonicalize().ok());
    Ok(start
        .ancestors()
        .take_while(|path| *path == start || home.as_deref() != Some(*path))
        .find(|path| path.join(".git").exists())
        .map(Path::to_path_buf)
        .unwrap_or(start))
}

/// Describe how a folder will be grouped for tracking in CLI onboarding.
pub fn tracking_scope(root: &Path) -> &'static str {
    if root.join(".git").exists() {
        "Git project"
    } else {
        "standalone folder"
    }
}

/// Keep the project-local credential file out of Git without editing a
/// project's shared `.gitignore`.
pub fn exclude_local_config(root: &Path) -> io::Result<()> {
    let tracked = Command::new("git")
        .args(["ls-files", "--error-unmatch", "--", ".hackai.cfg"])
        .current_dir(root)
        .output()?;
    if tracked.status.success() {
        eprintln!(
            ".hackai.cfg is already tracked by Git; remove it from the index and rotate the exposed API key."
        );
        return Ok(());
    }
    let output = Command::new("git")
        .args(["rev-parse", "--git-path", "info/exclude"])
        .current_dir(root)
        .output()?;
    if !output.status.success() {
        return Ok(());
    }
    let git_path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if git_path.is_empty() {
        return Ok(());
    }
    let path = PathBuf::from(&git_path);
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    let existing = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    if existing.lines().any(|line| line.trim() == ".hackai.cfg") {
        return Ok(());
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if !existing.is_empty() && !existing.ends_with('\n') {
        writeln!(file)?;
    }
    writeln!(
        file,
        "# Keep HackAI's project-local API key private\n.hackai.cfg"
    )
}

pub fn state_dir(root: &Path) -> PathBuf {
    let dot_git = root.join(".git");
    if let Ok(content) = fs::read_to_string(&dot_git)
        && let Some(gitdir) = content.trim().strip_prefix("gitdir:")
    {
        let gitdir_path = Path::new(gitdir.trim());
        let resolved = if gitdir_path.is_absolute() {
            gitdir_path.to_path_buf()
        } else {
            root.join(gitdir_path)
        };
        return resolved.join("hackai");
    }
    if dot_git.is_dir() {
        dot_git.join("hackai")
    } else {
        root.join(".hackai")
    }
}

/// Replace a completed temporary file. Unix rename replaces an existing
/// destination atomically; Windows requires moving the old destination aside
/// first, with rollback if installing the new file fails.
pub fn replace_file(temporary: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(not(windows))]
    {
        fs::rename(temporary, destination)
    }
    #[cfg(windows)]
    {
        match fs::rename(temporary, destination) {
            Ok(()) => Ok(()),
            Err(rename_error) if destination.exists() => {
                let backup = temporary.with_extension("backup");
                fs::rename(destination, &backup).map_err(|backup_error| {
                    io::Error::other(format!(
                        "could not replace {}: {rename_error}; could not stage previous file: {backup_error}",
                        destination.display()
                    ))
                })?;
                match fs::rename(temporary, destination) {
                    Ok(()) => {
                        let _ = fs::remove_file(backup);
                        Ok(())
                    }
                    Err(install_error) => match fs::rename(&backup, destination) {
                        Ok(()) => Err(install_error),
                        Err(rollback_error) => Err(io::Error::other(format!(
                            "could not install {}: {install_error}; could not restore previous file: {rollback_error}",
                            destination.display()
                        ))),
                    },
                }
            }
            Err(error) => Err(error),
        }
    }
}

pub fn is_tracked(root: &Path) -> bool {
    state_dir(root).join("tracked").is_file()
}

const UPLOAD_CONSENT_FILE: &str = "server-upload-consent";
const UPLOAD_AUTHORIZED_FILE: &str = "server-upload-authorized";

pub fn server_upload_consented(root: &Path) -> bool {
    fs::read_to_string(state_dir(root).join(UPLOAD_CONSENT_FILE))
        .map(|value| value.trim() == "yes")
        .unwrap_or(false)
}

fn background_projects_file() -> io::Result<PathBuf> {
    let base = dirs::data_local_dir()
        .or_else(dirs::config_dir)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user data directory not found"))?;
    Ok(base.join("hackai").join("background-projects.json"))
}

pub fn background_projects() -> io::Result<Vec<PathBuf>> {
    let file = background_projects_file()?;
    match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub fn register_background_project(root: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    let mut projects = background_projects()?;
    if !projects.contains(&root) {
        projects.push(root);
    }
    write_background_projects(projects)
}

pub fn unregister_background_project(root: &Path) -> io::Result<Vec<PathBuf>> {
    let root = root.canonicalize()?;
    let projects: Vec<PathBuf> = background_projects()?
        .into_iter()
        .filter(|project| project != &root)
        .collect();
    write_background_projects(projects.clone())?;
    Ok(projects)
}

fn write_background_projects(projects: Vec<PathBuf>) -> io::Result<()> {
    let file = background_projects_file()?;
    let parent = file
        .parent()
        .ok_or_else(|| io::Error::other("background registry has no parent"))?;
    fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec(&projects).map_err(io::Error::other)?;
    let temporary = file.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(&temporary, bytes)?;
    replace_file(&temporary, &file)
}

pub fn write_server_upload_consent(root: &Path, consented: bool) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join(UPLOAD_CONSENT_FILE),
        if consented { "yes\n" } else { "no\n" },
    )
}

pub fn mark_server_upload_authorized(root: &Path) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    fs::write(directory.join(UPLOAD_AUTHORIZED_FILE), b"authorized\n")
}

pub fn clear_server_upload_authorization(root: &Path) -> io::Result<()> {
    match fs::remove_file(state_dir(root).join(UPLOAD_AUTHORIZED_FILE)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub struct TrackerConfig {
    pub checkpoint_turn_interval: u16,
}
impl Default for TrackerConfig {
    fn default() -> Self {
        Self {
            checkpoint_turn_interval: 5,
        }
    }
}

pub fn tracker_config(root: &Path) -> io::Result<TrackerConfig> {
    let path = state_dir(root).join("config.json");
    let config = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => TrackerConfig::default(),
        Err(error) => return Err(error),
    };
    if !(5..=100).contains(&config.checkpoint_turn_interval) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "checkpoint_turn_interval must be between 5 and 100",
        ));
    }
    Ok(config)
}

pub fn write_config(root: &Path, config: &TrackerConfig) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("config.json"),
        serde_json::to_vec_pretty(config).map_err(io::Error::other)?,
    )
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct CheckpointState {
    pub turns_since_nudge: u16,
    pub last_nudge_unix: u64,
}

pub fn checkpoint_state_path(root: &Path) -> PathBuf {
    state_dir(root).join("checkpoint-state.json")
}

pub fn read_checkpoint_state(root: &Path) -> io::Result<CheckpointState> {
    let path = checkpoint_state_path(root);
    let state = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => CheckpointState::default(),
        Err(error) => return Err(error),
    };
    Ok(state)
}

pub fn write_checkpoint_state(root: &Path, state: &CheckpointState) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    fs::write(
        directory.join("checkpoint-state.json"),
        serde_json::to_vec(state).map_err(io::Error::other)?,
    )
}

/// Cursor tracking for append-only local logs. Each cursor advances only after
/// the server acknowledges the corresponding sync snapshot.
/// Stored as byte offset to handle partial line writes correctly.
#[derive(Debug, Deserialize, Serialize, Default)]
pub struct EventLogCursors {
    #[serde(default)]
    pub prompt: EventLogPosition,
    #[serde(default)]
    pub harness: EventLogPosition,
    #[serde(default)]
    pub feedback: EventLogPosition,
}

#[derive(Debug, Deserialize, Serialize, Default)]
pub struct EventLogPosition {
    offset: usize,
    anchor: String,
}

fn event_log_cursors_path(root: &Path) -> PathBuf {
    state_dir(root).join("event-log-cursors.json")
}

pub fn read_event_log_cursors(root: &Path) -> io::Result<EventLogCursors> {
    let path = event_log_cursors_path(root);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(EventLogCursors::default()),
        Err(error) => Err(error),
    }
}

pub fn write_event_log_cursors(root: &Path, cursors: &EventLogCursors) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let bytes = serde_json::to_vec(cursors).map_err(io::Error::other)?;
    let temporary = directory.join(format!("event-log-cursors.{}.tmp", Uuid::new_v4()));
    let destination = event_log_cursors_path(root);
    let result = fs::write(&temporary, bytes).and_then(|()| replace_file(&temporary, &destination));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

/// Only acknowledge newline-terminated records. If the acknowledged boundary
/// changed during truncation or rotation, restart from the beginning.
pub fn read_event_log_since(
    repo_root: &Path,
    name: &str,
    cursor: &EventLogPosition,
) -> io::Result<(Vec<Value>, EventLogPosition)> {
    let content = match fs::read(state_dir(repo_root).join(name)) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok((Vec::new(), EventLogPosition::default()));
        }
        Err(error) => return Err(error),
    };
    let anchor = |offset: usize| {
        format!(
            "{:x}",
            Sha256::digest(&content[offset.saturating_sub(256)..offset])
        )
    };
    let start = if cursor.offset <= content.len() && cursor.anchor == anchor(cursor.offset) {
        cursor.offset
    } else {
        0
    };
    let end = content[start..]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(start, |position| start + position + 1);
    let mut events = Vec::new();
    let mut skipped = 0_usize;
    for line in content[start..end].split(|&byte| byte == b'\n') {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(event) if event.is_object() => events.push(event),
            _ => skipped += 1,
        }
    }
    if skipped > 0 {
        eprintln!("Skipped {skipped} malformed record(s) in {name}.");
    }
    Ok((
        events,
        EventLogPosition {
            offset: end,
            anchor: anchor(end),
        },
    ))
}

/// Store a short agent-authored coaching note requested by the user. Unlike
/// transcripts, this is an explicit opt-in export artifact and is bounded at
/// write time so it cannot become a covert prompt log.
pub fn feedback_enabled(root: &Path) -> bool {
    !state_dir(root).join("feedback-disabled").exists()
}

pub fn write_user_feedback(root: &Path, feedback: &str) -> io::Result<()> {
    write_checkpoint_feedback(root, feedback, None)
}

pub fn write_checkpoint_feedback(
    root: &Path,
    feedback: &str,
    annotation: Option<&Annotation<'_>>,
) -> io::Result<()> {
    if !feedback_enabled(root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "feedback is disabled for this repository",
        ));
    }
    let feedback = feedback.trim();
    if feedback.is_empty() || feedback.split_whitespace().count() > 50 || feedback.len() > 600 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "feedback must contain 1 through 50 words",
        ));
    }
    if feedback.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "feedback must not contain control characters",
        ));
    }
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let record = serde_json::json!({
        "recorded_at_unix_ms": now_millis()?,
        "feedback": feedback,
        "annotation_label": annotation.map(|value| value.label),
        "annotation_events": annotation.map_or(&[][..], |value| value.evidence),
    });
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("user-feedback.jsonl"))?;
    writeln!(
        file,
        "{}",
        serde_json::to_string(&record).map_err(io::Error::other)?
    )?;
    Ok(())
}

fn now_millis() -> io::Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
        .and_then(|duration| i64::try_from(duration.as_millis()).map_err(io::Error::other))
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct OfflineQueueItem {
    pub id: String,
    pub repo_root: String,
    pub project_name: String,
    pub payload: crate::api::SyncPayload,
    pub created_at: u64,
    pub attempts: u32,
    #[serde(default)]
    pub next_attempt_at: u64,
    #[serde(default)]
    pub destination: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct SignedQueue<T> {
    items: T,
    mac: String,
    #[serde(default)]
    local_key: bool,
}

fn queue_path(root: &Path) -> PathBuf {
    state_dir(root).join("sync_queue.json")
}

pub fn read_queue(root: &Path) -> io::Result<Vec<OfflineQueueItem>> {
    let path = queue_path(root);
    let content = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let queue: SignedQueue<&serde_json::value::RawValue> =
        serde_json::from_str(&content).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("sync queue is corrupt or uses the legacy unsigned format: {error}"),
            )
        })?;
    let payload = compact_queue_json(queue.items.get());
    if payload == b"[]" {
        return Ok(Vec::new());
    }
    let key = if queue.local_key {
        fs::read(queue_key_path(root))?
    } else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "this offline queue uses the retired system-keychain format; it was left untouched. Run `hackai queue clear` to discard it, then sync again",
        ));
    };
    let expected = queue_mac(&key, &payload);
    if !constant_time_eq(queue.mac.as_bytes(), expected.as_bytes()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "sync queue integrity check failed",
        ));
    }
    serde_json::from_str(queue.items.get()).map_err(io::Error::other)
}

fn write_queue(root: &Path, queue: &[OfflineQueueItem]) -> io::Result<()> {
    if queue.is_empty() {
        return match fs::remove_file(queue_path(root)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let payload = serde_json::to_vec(queue).map_err(io::Error::other)?;
    let signed = SignedQueue {
        items: queue.to_vec(),
        mac: queue_mac(&local_queue_key(root)?, &payload),
        local_key: true,
    };
    let bytes = serde_json::to_vec_pretty(&signed).map_err(io::Error::other)?;
    let temporary = directory.join(format!("sync_queue.{}.tmp", Uuid::new_v4()));
    let destination = queue_path(root);
    let result = fs::write(&temporary, bytes).and_then(|()| replace_file(&temporary, &destination));
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

pub fn acquire_sync_lock(root: &Path) -> io::Result<fs::File> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("sync.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(fs::TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "another sync is already running for this project",
        )),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

fn with_queue_lock<T>(root: &Path, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.join("sync_queue.lock"))?;
    lock.lock()?;
    let result = action();
    drop(lock);
    result
}

pub fn clear_queue(root: &Path) -> io::Result<()> {
    with_queue_lock(root, || write_queue(root, &[]))
}

pub enum QueueResult {
    Uploaded,
    Retry { attempts: u32, next_attempt_at: u64 },
}

fn reconcile_queue(
    queue: &mut Vec<OfflineQueueItem>,
    results: &std::collections::HashMap<String, QueueResult>,
) {
    queue.retain_mut(|item| match results.get(&item.id) {
        Some(QueueResult::Uploaded) => false,
        Some(QueueResult::Retry {
            attempts,
            next_attempt_at,
        }) => {
            item.attempts = item.attempts.max(*attempts);
            item.next_attempt_at = item.next_attempt_at.max(*next_attempt_at);
            true
        }
        None => true,
    });
}

pub fn apply_queue_results(
    root: &Path,
    results: &std::collections::HashMap<String, QueueResult>,
) -> io::Result<Vec<OfflineQueueItem>> {
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        if !results.is_empty() && !queue.is_empty() {
            reconcile_queue(&mut queue, results);
            write_queue(root, &queue)?;
        }
        Ok(queue)
    })
}

fn compact_queue_json(json: &str) -> Vec<u8> {
    let mut inside_string = false;
    let mut escaped = false;
    json.bytes()
        .filter(|&byte| {
            if inside_string {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    inside_string = false;
                }
                true
            } else {
                inside_string = byte == b'"';
                !byte.is_ascii_whitespace()
            }
        })
        .collect()
}

pub fn queue_destination(server: &str, token: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("{server}\n{token}").as_bytes())
    )
}

fn queue_key_path(root: &Path) -> PathBuf {
    state_dir(root).join("sync-queue.key")
}

fn local_queue_key(root: &Path) -> io::Result<Vec<u8>> {
    let path = queue_key_path(root);
    match fs::read(&path) {
        Ok(key) => return Ok(key),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let key = format!("{}{}", Uuid::new_v4(), Uuid::new_v4()).into_bytes();
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    std::io::Write::write_all(&mut file, &key)?;
    file.sync_all()?;
    Ok(key)
}

fn queue_mac(key: &[u8], payload: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut padded_key = [0_u8; BLOCK];
    let source = if key.len() > BLOCK {
        Sha256::digest(key).to_vec()
    } else {
        key.to_vec()
    };
    padded_key[..source.len()].copy_from_slice(&source);
    let inner_key: Vec<u8> = padded_key.iter().map(|byte| byte ^ 0x36).collect();
    let outer_key: Vec<u8> = padded_key.iter().map(|byte| byte ^ 0x5c).collect();
    let mut inner = Sha256::new();
    inner.update(&inner_key);
    inner.update(payload);
    let mut outer = Sha256::new();
    outer.update(&outer_key);
    outer.update(inner.finalize());
    format!("{:x}", outer.finalize())
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

pub fn enqueue_sync(
    root: &Path,
    repo_root: &Path,
    payload: crate::api::SyncPayload,
    destination: Option<String>,
) -> io::Result<()> {
    let project_name = repo_root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("unknown")
        .to_string();
    let item = OfflineQueueItem {
        id: uuid::Uuid::new_v4().to_string(),
        repo_root: repo_root.display().to_string(),
        project_name,
        payload,
        created_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs(),
        attempts: 0,
        next_attempt_at: 0,
        destination,
    };
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        queue.push(item);
        write_queue(root, &queue)
    })
}

/// Bind snapshots created before credentials were available to the account
/// selected for this same project. They remain signed locally until then.
pub fn bind_unbound_queue(root: &Path, destination: &str) -> io::Result<usize> {
    with_queue_lock(root, || {
        let mut queue = read_queue(root)?;
        let mut bound = 0;
        for item in &mut queue {
            if item.destination.is_none() && Path::new(&item.repo_root) == root {
                item.destination = Some(destination.to_owned());
                bound += 1;
            }
        }
        if bound > 0 {
            write_queue(root, &queue)?;
        }
        Ok(bound)
    })
}

pub fn audit(root: &Path, action: &str) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("audit.jsonl"))?;
    writeln!(file, "{{\"time\":{seconds},\"action\":\"{action}\"}}")
}

pub fn safe_terminal(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if let Some(&next) = chars.peek() {
                if next == '[' {
                    chars.next();
                    for inner in chars.by_ref() {
                        if ('@'..='~').contains(&inner) {
                            break;
                        }
                    }
                } else if next == ']' {
                    chars.next();
                    let mut prev = ' ';
                    for inner in chars.by_ref() {
                        if inner == '\u{07}' || (prev == '\u{1b}' && inner == '\\') {
                            break;
                        }
                        prev = inner;
                    }
                } else {
                    chars.next();
                }
            }
        } else if !c.is_control() {
            output.push(c);
        }
    }
    output
}

#[derive(Deserialize)]
struct LocalAnnotationFile {
    #[serde(alias = "window")]
    session_key: String,
    label: String,
    evidence: serde_json::Value,
}

pub fn read_local_annotations(repo_root: &Path) -> Vec<serde_json::Value> {
    let s = state_dir(repo_root);
    let path = s.join("annotations.jsonl");
    let Ok(content) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    content
        .lines()
        .filter_map(|line| serde_json::from_str::<LocalAnnotationFile>(line).ok())
        .filter_map(|a| {
            let evidence = match a.evidence {
                serde_json::Value::String(value) => value,
                value @ serde_json::Value::Array(_) => value.to_string(),
                _ => return None,
            };
            if evidence.trim().is_empty() || evidence.len() > 1024 {
                return None;
            }
            Some(serde_json::json!({
                "session_key": a.session_key,
                "label": a.label,
                "evidence": evidence,
            }))
        })
        .collect()
}

pub fn read_token_usage(root: &Path) -> io::Result<Vec<hackai_schema::SessionTokenUsage>> {
    match fs::read(state_dir(root).join("token-usage.json")) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub fn save_token_usage(
    root: &Path,
    additions: Vec<hackai_schema::SessionTokenUsage>,
) -> io::Result<()> {
    if additions.is_empty() {
        return Ok(());
    }
    let mut usage = read_token_usage(root)?
        .into_iter()
        .map(|sample| (sample.session_digest.clone(), sample))
        .collect::<std::collections::BTreeMap<_, _>>();
    for sample in additions {
        usage
            .entry(sample.session_digest.clone())
            .and_modify(|current| {
                current.input_tokens = current.input_tokens.max(sample.input_tokens);
                current.output_tokens = current.output_tokens.max(sample.output_tokens);
            })
            .or_insert(sample);
    }
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let temp = directory.join(format!("token-usage.{}.tmp", Uuid::new_v4()));
    let bytes =
        serde_json::to_vec(&usage.into_values().collect::<Vec<_>>()).map_err(io::Error::other)?;
    let destination = directory.join("token-usage.json");
    let result = fs::write(&temp, bytes).and_then(|()| replace_file(&temp, &destination));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn session_title_path(root: &Path, session: &str) -> PathBuf {
    state_dir(root)
        .join("session-titles")
        .join(format!("{:x}", Sha256::digest(session.as_bytes())))
}

pub fn save_claude_session_title(root: &Path, session: &str, transcript: &str) -> io::Result<()> {
    let title = transcript
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|record| record["type"] == "custom-title");
    if let Some(record) = title
        && let Some(title) = record["customTitle"].as_str()
    {
        save_session_title(root, session, title)?;
    }
    Ok(())
}

pub fn save_session_title(root: &Path, session: &str, title: &str) -> io::Result<()> {
    let title = title.trim();
    if !title.is_empty()
        && title.len() <= 120
        && !title.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        let path = session_title_path(root, session);
        fs::create_dir_all(state_dir(root).join("session-titles"))?;
        fs::write(path, title)?;
    }
    Ok(())
}

pub fn session_title(root: &Path, session: &str) -> Option<String> {
    fs::read_to_string(session_title_path(root, session)).ok()
}

pub fn read_local_episodes(repo_root: &Path) -> Vec<serde_json::Value> {
    let path = state_dir(repo_root).join("episodes.json");
    let Ok(content) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&content).unwrap_or_default()
}

/// Return the repository-local append-only event database.
pub fn event_store_path(root: &Path) -> PathBuf {
    state_dir(root).join("events.sqlite")
}

/// Find Claude Code transcripts for this checkout. Compaction artifacts are
/// skipped because they replay already-seen turns.
pub fn discover_claude_transcripts(repo_root: &Path) -> io::Result<Vec<PathBuf>> {
    let Some(home) = dirs::home_dir() else {
        return Ok(Vec::new());
    };
    let directory = home
        .join(".claude/projects")
        .join(claude_project_key(repo_root));
    discover_jsonl_files(&directory, true)
}

fn claude_project_key(repo_root: &Path) -> String {
    repo_root
        .to_string_lossy()
        .replace(['/', '\\'], "-")
        .to_owned()
}

/// Locate Codex rollout files below `$CODEX_HOME/sessions`, falling back to
/// `~/.codex/sessions`.
pub fn discover_codex_rollouts() -> io::Result<Vec<PathBuf>> {
    let base = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".codex")));
    match base {
        Some(base) => discover_files_named(&base.join("sessions"), "rollout-", ".jsonl"),
        None => Ok(Vec::new()),
    }
}

/// Gemini CLI keeps resumable chats beneath a per-user temporary project tree.
/// The directory name is not stable across releases, so callers must still
/// confirm the structured working directory inside each JSONL record.
pub fn discover_gemini_sessions() -> io::Result<Vec<PathBuf>> {
    let Some(home) = dirs::home_dir() else {
        return Ok(Vec::new());
    };
    discover_files_named(&home.join(".gemini/tmp"), "session-", ".jsonl")
}

/// Discover OpenCode's SQLite database. Prefer its own path resolver, then
/// use documented environment/XDG fallbacks when the executable is absent.
pub fn discover_opencode_database() -> Option<PathBuf> {
    if let Ok(output) = Command::new("opencode")
        .args(["debug", "paths", "db"])
        .output()
        && output.status.success()
        && let Ok(path) = String::from_utf8(output.stdout)
    {
        let candidate = PathBuf::from(path.trim());
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let candidate = std::env::var_os("OPENCODE_DB")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .map(|base| base.join("opencode/opencode.db"))
        })
        .or_else(|| dirs::home_dir().map(|home| home.join(".local/share/opencode/opencode.db")));
    candidate.filter(|path| path.is_file())
}

fn discover_jsonl_files(directory: &Path, skip_compactions: bool) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension == "jsonl")
            && (!skip_compactions
                || !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("agent-acompact-")))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

fn discover_files_named(
    directory: &Path,
    prefix: &str,
    extension: &str,
) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(files),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if path.is_dir() {
            files.extend(discover_files_named(&path, prefix, extension)?);
        } else if path.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(extension))
        {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Append derived normalized events to the repository-local SQLite store.
/// Raw transcript records are deliberately rejected: callers may persist
/// feature objects, never prompt text, code, or tool output.
pub fn clock_millis() -> io::Result<i64> {
    let elapsed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?;
    i64::try_from(elapsed.as_millis()).map_err(io::Error::other)
}

fn pause_db(root: &Path) -> std::path::PathBuf {
    state_dir(root).join("tracking-pauses.sqlite")
}

pub fn pause_windows(root: &Path) -> io::Result<Vec<(i64, i64)>> {
    let mut windows = match std::fs::read_to_string(state_dir(root).join("history-cutoff-ms")) {
        Ok(cutoff) => vec![(
            i64::MIN,
            cutoff.trim().parse::<i64>().map_err(io::Error::other)?,
        )],
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error),
    };
    let path = pause_db(root);
    if !path.exists() {
        return Ok(windows);
    }
    let db = rusqlite::Connection::open(path).map_err(io::Error::other)?;
    let mut query = db
        .prepare("SELECT start_ms, end_ms FROM pauses")
        .map_err(io::Error::other)?;
    let pauses = query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(io::Error::other)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
    windows.extend(pauses);
    Ok(windows)
}

pub fn within_pause(windows: &[(i64, i64)], timestamp: i64) -> bool {
    windows
        .iter()
        .any(|&(start, end)| start <= timestamp && timestamp < end)
}

pub fn tracking_paused(root: &Path) -> io::Result<bool> {
    Ok(within_pause(&pause_windows(root)?, clock_millis()?))
}

pub fn set_tracking_pause(root: &Path, minutes: Option<u16>) -> io::Result<()> {
    if !state_dir(root).join("tracked").is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "directory is not tracked",
        ));
    }
    let now = clock_millis()?;
    let mut db = rusqlite::Connection::open(pause_db(root)).map_err(io::Error::other)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS pauses (start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL)",
    )
    .map_err(io::Error::other)?;
    let tx = db
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(io::Error::other)?;
    tx.execute(
        "UPDATE pauses SET end_ms = ?1 WHERE start_ms <= ?1 AND end_ms > ?1",
        [now],
    )
    .map_err(io::Error::other)?;
    if let Some(minutes) = minutes {
        tx.execute(
            "INSERT INTO pauses VALUES (?1, ?2)",
            [now, now + i64::from(minutes) * 60_000],
        )
        .map_err(io::Error::other)?;
    }
    tx.commit().map_err(io::Error::other)
}

pub fn append_normalized_events(root: &Path, events: &[serde_json::Value]) -> io::Result<usize> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let database = rusqlite::Connection::open(event_store_path(root))
        .map_err(|error| io::Error::other(format!("open event store: {error}")))?;
    database
        .execute_batch(
            "PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            CREATE TABLE IF NOT EXISTS event_store_meta (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            INSERT OR IGNORE INTO event_store_meta (key, value)
                VALUES ('schema_version', '1');
            CREATE TABLE IF NOT EXISTS normalized_events (
                event_id TEXT PRIMARY KEY,
                occurred_at_ms INTEGER NOT NULL,
                source TEXT NOT NULL,
                session_id TEXT NOT NULL,
                payload_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS normalized_events_time
                ON normalized_events (occurred_at_ms);",
        )
        .map_err(|error| io::Error::other(format!("initialize event store: {error}")))?;
    let transaction = database
        .unchecked_transaction()
        .map_err(|error| io::Error::other(format!("begin event store transaction: {error}")))?;
    let pauses = pause_windows(root)?;
    let mut inserted = 0_usize;
    for event in events {
        if contains_raw_transcript_field(event) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "normalized event contains a raw transcript field",
            ));
        }
        let id = event
            .get("id")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "normalized event missing id")
            })?;
        let occurred_at = event
            .get("occurred_at")
            .and_then(|value| value.as_i64())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "normalized event missing time")
            })?;
        let source = event
            .get("source")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "normalized event missing source",
                )
            })?;
        let session = event
            .get("session")
            .and_then(|value| value.as_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "normalized event missing session",
                )
            })?;
        if within_pause(&pauses, occurred_at) {
            continue;
        }
        let payload = serde_json::to_string(event).map_err(io::Error::other)?;
        inserted += transaction
            .execute(
                "INSERT INTO normalized_events (event_id, occurred_at_ms, source, session_id, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(event_id) DO UPDATE
                 SET session_id = excluded.session_id, payload_json = excluded.payload_json
                 WHERE normalized_events.source = 'OpenCode' AND excluded.source = 'OpenCode'
                   AND normalized_events.occurred_at_ms = excluded.occurred_at_ms
                   AND normalized_events.session_id <> excluded.session_id",
                rusqlite::params![id, occurred_at, source, session, payload],
            )
            .map_err(|error| io::Error::other(format!("write event store: {error}")))?;
    }
    transaction
        .commit()
        .map_err(|error| io::Error::other(format!("commit event store: {error}")))?;
    Ok(inserted)
}

/// Replace one harness' derived history during discovery. Transcript event
/// IDs are stable, but a previous CLI version associated Codex rollouts using
/// a loose text search. Rebuilding only that harness preserves all git and
/// other-harness observations.
#[allow(dead_code)]
pub fn remove_events_from_source(root: &Path, source: &str) -> io::Result<usize> {
    let path = event_store_path(root);
    if !path.exists() {
        return Ok(0);
    }
    let database = rusqlite::Connection::open(path)
        .map_err(|error| io::Error::other(format!("open event store: {error}")))?;
    database
        .execute(
            "DELETE FROM normalized_events WHERE source = ?1",
            rusqlite::params![source],
        )
        .map_err(|error| io::Error::other(format!("remove harness events: {error}")))
}

/// Import sources independently so a malformed transcript cannot drop its peers.
pub fn import_collected_events<F>(
    root: &Path,
    sources: &[&Path],
    mut parser: F,
) -> io::Result<(usize, usize)>
where
    F: FnMut(&Path) -> io::Result<Vec<hackai_schema::NormalizedEvent<String, String>>>,
{
    let mut stored = 0;
    let mut failures = 0;
    for source in sources {
        let events = match parser(source) {
            Ok(events) => events,
            Err(error) => {
                failures += 1;
                eprintln!("Skipped one transcript: {error}");
                continue;
            }
        };
        if !events.is_empty() {
            let records = events
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()
                .map_err(io::Error::other)?;
            stored += append_normalized_events(root, &records)?;
        }
    }
    Ok((stored, failures))
}

fn contains_raw_transcript_field(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(object) => object.iter().any(|(key, value)| {
            matches!(
                key.as_str(),
                "text" | "content" | "output" | "prompt_text" | "raw"
            ) || contains_raw_transcript_field(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(contains_raw_transcript_field),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{discover_files_named, discover_jsonl_files};
    use std::fs;

    fn temporary_directory(label: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("hackai-state-{label}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&directory).unwrap_or_else(|_| unreachable!());
        directory
    }

    #[test]
    fn queue_results_preserve_new_entries_and_cannot_restore_removed_entries() -> std::io::Result<()>
    {
        let fixture = |id: &str, attempts: u32| {
            serde_json::from_value::<super::OfflineQueueItem>(serde_json::json!({
                "id": id, "repo_root": "/test", "project_name": "test", "created_at": 1,
                "attempts": attempts, "next_attempt_at": 120,
                "payload": {
                    "annotations": [], "episodes": [],
                    "prompt_metrics": [], "prompt_events": [], "adapter_sha256": {},
                    "annotation_policy_sha256": "", "cli_release_sha256": ""
                }
            }))
            .map_err(std::io::Error::other)
        };
        let mut queue = vec![
            fixture("uploaded", 1)?,
            fixture("retried", 4)?,
            fixture("new", 0)?,
        ];
        let results = std::collections::HashMap::from([
            ("uploaded".into(), super::QueueResult::Uploaded),
            (
                "retried".into(),
                super::QueueResult::Retry {
                    attempts: 2,
                    next_attempt_at: 60,
                },
            ),
            (
                "already-removed".into(),
                super::QueueResult::Retry {
                    attempts: 1,
                    next_attempt_at: 60,
                },
            ),
        ]);
        super::reconcile_queue(&mut queue, &results);
        assert_eq!(
            queue
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["retried", "new"]
        );
        assert_eq!((queue[0].attempts, queue[0].next_attempt_at), (4, 120));
        Ok(())
    }

    #[test]
    fn signed_queue_bytes_are_preserved_across_schema_changes() -> std::io::Result<()> {
        let original = serde_json::json!([{"note": "spaces, a quote \" and slash \\"}]);
        let compact = serde_json::to_vec(&original).map_err(std::io::Error::other)?;
        let pretty = serde_json::to_string_pretty(&original).map_err(std::io::Error::other)?;
        assert_eq!(compact, super::compact_queue_json(&pretty));
        Ok(())
    }

    #[test]
    fn queue_destinations_are_bound_to_credentials_and_server() {
        let original = super::queue_destination("https://one.example", "original-key");
        assert_ne!(
            original,
            super::queue_destination("https://two.example", "original-key")
        );
        assert_ne!(
            original,
            super::queue_destination("https://one.example", "replacement-key")
        );
        assert_eq!(
            original,
            super::queue_destination("https://one.example", "original-key")
        );
    }

    #[test]
    fn hook_cursor_retries_partial_records_and_recovers_after_rotation() -> std::io::Result<()> {
        let root = temporary_directory("hook-cursor");
        let directory = super::state_dir(&root);
        fs::create_dir_all(&directory)?;
        let path = directory.join("events.jsonl");
        fs::write(&path, b"{\"id\":1}\n{\"id\":")?;
        let (events, cursor) =
            super::read_event_log_since(&root, "events.jsonl", &Default::default())?;
        assert_eq!(events, vec![serde_json::json!({"id":1})]);
        fs::write(&path, b"{\"id\":1}\n{\"id\":2}\n")?;
        let (events, cursor) = super::read_event_log_since(&root, "events.jsonl", &cursor)?;
        assert_eq!(events, vec![serde_json::json!({"id":2})]);
        fs::write(&path, b"{\"id\":30}\n{\"id\":40}\n")?;
        let (events, _) = super::read_event_log_since(&root, "events.jsonl", &cursor)?;
        assert_eq!(
            events,
            vec![serde_json::json!({"id":30}), serde_json::json!({"id":40})]
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn resumed_tracking_still_filters_history_from_the_pause() -> std::io::Result<()> {
        let root = temporary_directory("pause-history");
        fs::create_dir_all(super::state_dir(&root))?;
        fs::write(super::state_dir(&root).join("tracked"), b"v1")?;
        super::set_tracking_pause(&root, Some(30))?;
        assert!(super::tracking_paused(&root)?);
        let windows = super::pause_windows(&root)?;
        let start = windows[0].0;
        let db =
            rusqlite::Connection::open(super::pause_db(&root)).map_err(std::io::Error::other)?;
        db.execute("UPDATE pauses SET start_ms = ?1", [start - 1_000])
            .map_err(std::io::Error::other)?;
        super::set_tracking_pause(&root, None)?;
        assert!(!super::tracking_paused(&root)?);
        let events = [
            serde_json::json!({"id":"before","occurred_at":start-1001,"source":"Codex","session":"test"}),
            serde_json::json!({"id":"paused","occurred_at":start-1,"source":"Codex","session":"test"}),
        ];
        assert_eq!(super::append_normalized_events(&root, &events)?, 1);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn claude_discovery_skips_compaction_artifacts() {
        let directory = temporary_directory("claude-discovery");
        fs::write(directory.join("session.jsonl"), "{}").unwrap_or_else(|_| unreachable!());
        fs::write(directory.join("agent-acompact-old.jsonl"), "{}")
            .unwrap_or_else(|_| unreachable!());
        fs::write(directory.join("notes.txt"), "ignored").unwrap_or_else(|_| unreachable!());

        let files = discover_jsonl_files(&directory, true).unwrap_or_else(|_| unreachable!());
        let _ = fs::remove_dir_all(&directory);
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("session.jsonl"));
    }

    #[test]
    fn codex_discovery_recurses_and_filters_file_names() {
        let directory = temporary_directory("codex-discovery");
        let nested = directory.join("2026/11/23");
        fs::create_dir_all(&nested).unwrap_or_else(|_| unreachable!());
        fs::write(nested.join("rollout-one.jsonl"), "{}").unwrap_or_else(|_| unreachable!());
        fs::write(nested.join("session.jsonl"), "{}").unwrap_or_else(|_| unreachable!());

        let files = discover_files_named(&directory, "rollout-", ".jsonl")
            .unwrap_or_else(|_| unreachable!());
        let _ = fs::remove_dir_all(&directory);
        assert_eq!(files.len(), 1);
        assert!(files[0].ends_with("rollout-one.jsonl"));
    }
}

#[derive(Serialize)]
pub struct Annotation<'a> {
    #[serde(rename = "session_key")]
    pub window: &'a str,
    pub label: &'a str,
    pub user_role: &'a str,
    pub evidence: &'a [String],
    pub chapter_title: Option<&'a str>,
}

pub fn annotation_value<'a>(
    window: &'a str,
    label: &'a str,
    user_role: &'a str,
    evidence: &'a [String],
    chapter_title: Option<&'a str>,
) -> io::Result<Annotation<'a>> {
    if window.is_empty()
        || window.len() > 128
        || !matches!(
            label,
            "debugging" | "guided" | "delegated" | "reading" | "exploring"
        )
        || !matches!(user_role, "drove" | "steered" | "approved" | "absent")
        || evidence.is_empty()
        || evidence.len() > 16
        || evidence.iter().any(|value| {
            value.is_empty() || value.len() > 128 || value.chars().any(char::is_control)
        })
        || chapter_title
            .is_some_and(|title| title.len() > 120 || title.chars().any(char::is_control))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid advisory annotation",
        ));
    }
    Ok(Annotation {
        window,
        label,
        user_role,
        evidence,
        chapter_title,
    })
}

pub fn write_annotation(root: &Path, annotation: &Annotation<'_>) -> io::Result<()> {
    let directory = state_dir(root);
    fs::create_dir_all(&directory)?;
    let encoded = serde_json::to_string(annotation).map_err(io::Error::other)?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("annotations.jsonl"))?;
    writeln!(file, "{encoded}")?;
    audit(root, "annotate")
}

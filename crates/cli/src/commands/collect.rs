use crate::{TranscriptHarness, state};
use hackai_gitx;
#[cfg(test)]
use hackai_parser::codex_token_usage;
use hackai_parser::{
    codex_jsonl_file_matches_directory, codex_token_usage_file, gemini_token_usage,
    opencode_sqlite_token_usage, parse_aider_markdown, parse_codex_jsonl_file, parse_gemini_jsonl,
    parse_opencode_sqlite_for_directory,
};
use hackai_schema::NormalizedEvent;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn now_unix_millis() -> io::Result<i64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
        .and_then(|duration| i64::try_from(duration.as_millis()).map_err(io::Error::other))
}

fn read_git_cursor(root: &Path) -> io::Result<Option<i64>> {
    state::read_state_bytes(root, "git-observer.cursor-ms", 64).map(|value| {
        value.and_then(|bytes| {
            std::str::from_utf8(&bytes)
                .ok()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
    })
}

fn write_git_cursor(root: &Path, value: i64) -> io::Result<()> {
    state::write_state_file(root, "git-observer.cursor-ms", value.to_string().as_bytes())
}

fn discovered_session_name(source: &Path) -> String {
    source
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("discovered")
        .to_owned()
}

pub fn cmd_collect(repo: &Path, backfill_amp: bool) -> io::Result<()> {
    let root = state::root(repo)?;
    if state::tracking_paused(&root)? {
        println!("Collection paused.");
        return Ok(());
    }
    let mut imported_sources = 0_usize;
    let mut failures = 0_usize;
    let mut imported_events = 0_usize;

    let worktrees = state::linked_worktrees(&root);
    for source in state::discover_claude_transcripts(&root, &worktrees)? {
        let session = discovered_session_name(&source);
        match crate::commands::ingest::cmd_ingest(
            &root,
            TranscriptHarness::Claude,
            &source,
            session,
            None,
        ) {
            Ok(stored) => {
                imported_sources += 1;
                imported_events += stored;
            }
            Err(error) => {
                failures += 1;
                eprintln!(
                    "Could not ingest Claude transcript {}: {error}",
                    state::safe_terminal(&source.file_name().unwrap_or_default().to_string_lossy())
                );
            }
        }
    }

    // Codex stores every rollout in one global tree. Match project metadata before importing.
    let codex_sources: Vec<PathBuf> = state::discover_codex_rollouts()?
        .into_iter()
        .filter(|src| {
            match codex_jsonl_file_matches_directory(src, |candidate| {
                in_checkout(candidate, &root, &worktrees)
            }) {
                Ok(matches) => matches,
                Err(error) => {
                    failures += 1;
                    eprintln!(
                        "Skipped transcript {}: {error}",
                        state::safe_terminal(
                            &src.file_name().unwrap_or_default().to_string_lossy(),
                        )
                    );
                    false
                }
            }
        })
        .collect();
    let reimport = state::needs_reimport(&root)?;
    let pauses = state::pause_windows(&root)?;
    let mut token_usage = Vec::new();
    let codex_sources_refs: Vec<&Path> = codex_sources.iter().map(|s| s.as_ref()).collect();
    let (stored, skipped) =
        state::import_collected_events(&root, &codex_sources_refs, reimport, |src| {
            if let Some(usage) = codex_token_usage_file(src, &discovered_session_name(src), &pauses)
                .map_err(io::Error::other)?
            {
                token_usage.push(usage);
            }
            let session = discovered_session_name(src);
            let project = root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("project")
                .to_owned();
            let events = parse_codex_jsonl_file(src, project, None::<String>, session)
                .map_err(io::Error::other)?;
            Ok(events
                .into_iter()
                .map(|e| NormalizedEvent {
                    schema_version: e.schema_version,
                    id: e.id,
                    occurred_at: e.occurred_at,
                    kind: e.kind,
                    role: e.role,
                    source: hackai_schema::EventSource::Codex,
                    project: e.project,
                    session: e.session,
                    rel_path: e.rel_path,
                    prompt: e.prompt,
                    tool: e.tool,
                    change: e.change,
                    commit: e.commit,
                })
                .collect())
        })?;
    imported_events += stored;
    failures += skipped;
    imported_sources += codex_sources.len() - skipped;
    let mut reimport_failures = skipped;
    state::save_token_usage(&root, token_usage)?;

    // Gemini history
    let gemini_sources: Vec<PathBuf> = state::discover_gemini_sessions()?
        .into_iter()
        .filter(|src| match state::read_transcript_file(src) {
            Ok(transcript) => gemini_session_matches_root(&transcript, &root),
            Err(error) => {
                failures += 1;
                eprintln!(
                    "Skipped transcript {}: {error}",
                    state::safe_terminal(&src.file_name().unwrap_or_default().to_string_lossy(),)
                );
                false
            }
        })
        .collect();
    let mut gemini_usage = Vec::new();
    let gemini_sources_refs: Vec<&Path> = gemini_sources.iter().map(|s| s.as_ref()).collect();
    let (stored, skipped) =
        state::import_collected_events(&root, &gemini_sources_refs, false, |src| {
            let transcript = state::read_transcript_file(src)?;
            let session = discovered_session_name(src);
            gemini_usage.extend(gemini_token_usage(&transcript, &session, &pauses));
            let project = root
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("project")
                .to_owned();
            let events = parse_gemini_jsonl(&transcript, project, None::<String>, session)
                .map_err(io::Error::other)?;
            Ok(events
                .into_iter()
                .map(|e| NormalizedEvent {
                    schema_version: e.schema_version,
                    id: e.id,
                    occurred_at: e.occurred_at,
                    kind: e.kind,
                    role: e.role,
                    source: hackai_schema::EventSource::Gemini,
                    project: e.project,
                    session: e.session,
                    rel_path: e.rel_path,
                    prompt: e.prompt,
                    tool: e.tool,
                    change: e.change,
                    commit: e.commit,
                })
                .collect())
        })?;
    imported_events += stored;
    failures += skipped;
    imported_sources += gemini_sources.len() - skipped;
    state::save_token_usage(&root, gemini_usage)?;

    // Aider: `.aider.input.history` only repeats the prompts in this file.
    let aider_sources: Vec<PathBuf> = [root.join(".aider.chat.history.md")]
        .into_iter()
        .filter(|src| src.is_file())
        .collect();
    if !aider_sources.is_empty() {
        let aider_sources_refs: Vec<&Path> = aider_sources.iter().map(|s| s.as_ref()).collect();
        let (stored, skipped) =
            state::import_collected_events(&root, &aider_sources_refs, false, |src| {
                let transcript = state::read_transcript_file(src)?;
                let session = discovered_session_name(src);
                let project = root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("project")
                    .to_owned();
                let started_at = file_modified_millis(src)?;
                let events = parse_aider_markdown(
                    &transcript,
                    hackai_schema::UnixMillis(started_at),
                    project,
                    None::<String>,
                    session,
                );
                if reimport {
                    for old_session in [".aider.chat.history", ".aider.input"] {
                        state::remove_events(&root, "Aider", old_session)?;
                    }
                }
                Ok(events
                    .into_iter()
                    .map(|e| NormalizedEvent {
                        schema_version: e.schema_version,
                        id: e.id,
                        occurred_at: e.occurred_at,
                        kind: e.kind,
                        role: e.role,
                        source: hackai_schema::EventSource::Aider,
                        project: e.project,
                        session: e.session,
                        rel_path: e.rel_path,
                        prompt: e.prompt,
                        tool: e.tool,
                        change: e.change,
                        commit: e.commit,
                    })
                    .collect())
            })?;
        imported_events += stored;
        failures += skipped;
        imported_sources += aider_sources.len() - skipped;
        reimport_failures += skipped;
    }

    if reimport_failures == 0 {
        state::mark_reimported(&root)?;
    }

    // OpenCode: atomic replace
    if let Some(database) = state::discover_opencode_database() {
        let session = format!(
            "opencode-{}",
            root.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("project")
        );
        let (stored, skipped) =
            state::import_collected_events(&root, &[database.as_ref()], false, |src| {
                let project = root
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("project")
                    .to_owned();
                let events = parse_opencode_sqlite_for_directory(
                    src,
                    &root,
                    project,
                    None::<String>,
                    session.clone(),
                )
                .map_err(io::Error::other)?;
                Ok(events
                    .into_iter()
                    .map(|e| NormalizedEvent {
                        schema_version: e.schema_version,
                        id: e.id,
                        occurred_at: e.occurred_at,
                        kind: e.kind,
                        role: e.role,
                        source: hackai_schema::EventSource::OpenCode,
                        project: e.project,
                        session: e.session,
                        rel_path: e.rel_path,
                        prompt: e.prompt,
                        tool: e.tool,
                        change: e.change,
                        commit: e.commit,
                    })
                    .collect())
            })?;
        let usage =
            opencode_sqlite_token_usage(&database, &root, &pauses).map_err(io::Error::other)?;
        state::save_token_usage(&root, usage)?;
        imported_events += stored;
        failures += skipped;
        imported_sources += 1 - skipped;
    }

    if backfill_amp {
        let (sources, events, failed) = collect_amp_history(&root)?;
        imported_sources += sources;
        imported_events += events;
        failures += failed;
    }

    // Git observation runs after transcript ingestion so agent commits already
    // recorded from the transcript can be correlated with observed commits.
    if root.join(".git").exists()
        && let Err(error) = collect_git_evidence(&root, None)
    {
        eprintln!("Could not collect local git evidence: {error}");
    }
    println!(
        "Collected {imported_sources} source(s), stored {imported_events} new derived event(s), {failures} source(s) failed."
    );
    Ok(())
}

const AMP_LIST_LIMIT: usize = 16 * 1024 * 1024;
const AMP_EXPORT_LIMIT: usize = hackai_parser::MAX_JSONL_LINE_BYTES;
const AMP_BACKFILL_TOTAL_LIMIT: usize = 256 * 1024 * 1024;

/// Backfill the signed-in user's Amp threads through Amp's own CLI, so HackAI
/// never reads Amp credentials or bypasses Amp's access checks. Only exports
/// with a recorded workspace path matching this checkout are imported.
fn collect_amp_history(root: &Path) -> io::Result<(usize, usize, usize)> {
    let listing = match run_bounded_amp(&["threads", "list", "--json"], AMP_LIST_LIMIT) {
        Ok(output) => output,
        Err(error) => {
            eprintln!(
                "Amp history backfill unavailable: {error}. Sign in to Amp CLI and rerun `hackai collect --backfill`."
            );
            return Ok((0, 0, 1));
        }
    };
    let rows = parse_amp_listing(&listing)?;
    let mut imported_sources = 0;
    let mut imported_events = 0;
    let mut failures = 0;
    let mut exported_bytes = 0_usize;
    if rows.len() > 2_000 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Amp returned more than 2,000 threads; narrow the thread list and retry",
        ));
    }
    for (thread_id, listing_row) in rows {
        if amp_thread_has_project_path(&listing_row) && !amp_thread_matches_root(&listing_row, root)
        {
            continue;
        }
        let export = match run_bounded_amp(&["threads", "export", &thread_id], AMP_EXPORT_LIMIT) {
            Ok(export) => export,
            Err(error) => {
                eprintln!("Skipped Amp thread {thread_id}: {error}");
                failures += 1;
                continue;
            }
        };
        exported_bytes = exported_bytes.saturating_add(export.len());
        if exported_bytes > AMP_BACKFILL_TOTAL_LIMIT {
            return Err(io::Error::other(
                "Amp backfill exceeded the 256 MiB collection limit; narrow the thread list and retry",
            ));
        }
        let Ok(thread): Result<Value, _> = serde_json::from_slice(&export) else {
            failures += 1;
            continue;
        };
        if !amp_thread_matches_root(&listing_row, root) && !amp_thread_matches_root(&thread, root) {
            continue;
        }
        if state::feedback_enabled(root)
            && let Some(title) = thread.get("title").and_then(Value::as_str)
        {
            state::save_session_title(root, &thread_id, title)?;
        }
        let project = root
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("project")
            .to_owned();
        let events = match hackai_parser::parse_amp_export(
            std::str::from_utf8(&export).map_err(io::Error::other)?,
            project,
            None::<String>,
            thread_id.clone(),
        ) {
            Ok(events) => events,
            Err(error) => {
                eprintln!("Skipped Amp thread {thread_id}: {error}");
                failures += 1;
                continue;
            }
        };
        if !events.is_empty() {
            let records = events
                .iter()
                .map(serde_json::to_value)
                .collect::<Result<Vec<_>, _>>()
                .map_err(io::Error::other)?;
            imported_events += state::append_normalized_events(root, &records)?;
            imported_sources += 1;
        }
    }
    Ok((imported_sources, imported_events, failures))
}

/// Run an Amp CLI command with closed stdin, a bounded stdout capture, and a
/// timeout so an opt-in backfill cannot hang a tracking or sync invocation.
fn run_bounded_amp(args: &[&str], output_limit: usize) -> io::Result<Vec<u8>> {
    let mut child = Command::new("amp")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("Amp CLI stdout unavailable"))?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut bounded = stdout.take(output_limit.saturating_add(1) as u64);
        bounded.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(45);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Amp CLI command timed out",
            ));
        }
        thread::sleep(Duration::from_millis(25));
    };
    let bytes = reader
        .join()
        .map_err(|_| io::Error::other("Amp CLI output reader failed"))??;
    if !status.success() {
        return Err(io::Error::other("Amp CLI command failed"));
    }
    if bytes.len() > output_limit {
        return Err(io::Error::other("Amp CLI output exceeded the size limit"));
    }
    Ok(bytes)
}

fn parse_amp_listing(output: &[u8]) -> io::Result<Vec<(String, Value)>> {
    let mut roots = Vec::new();
    if let Ok(value) = serde_json::from_slice::<Value>(output) {
        roots.push(value);
    } else {
        for line in output.split(|byte| *byte == b'\n') {
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                roots.push(value);
            }
        }
    }
    if roots.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Amp thread list was not valid JSON",
        ));
    }
    fn visit(value: &Value, output: &mut Vec<(String, Value)>) {
        match value {
            Value::Object(fields) => {
                let id = fields
                    .get("id")
                    .or_else(|| fields.get("threadId"))
                    .or_else(|| fields.get("thread_id"))
                    .and_then(Value::as_str);
                if let Some(id) = id.filter(|id| is_amp_thread_id(id)) {
                    output.push((id.to_owned(), value.clone()));
                } else {
                    for child in fields.values() {
                        visit(child, output);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| visit(item, output)),
            _ => {}
        }
    }
    let mut threads = Vec::new();
    for root in &roots {
        visit(root, &mut threads);
    }
    threads.sort_by(|left, right| left.0.cmp(&right.0));
    threads.dedup_by(|left, right| left.0 == right.0);
    Ok(threads)
}

fn is_amp_thread_id(value: &str) -> bool {
    value.strip_prefix("T-").is_some_and(|suffix| {
        !suffix.is_empty()
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn amp_thread_matches_root(thread: &Value, root: &Path) -> bool {
    fn has_project_path(value: &Value, root: &Path) -> bool {
        match value {
            Value::Object(fields) => fields.iter().any(|(key, child)| {
                let is_path = matches!(
                    key.as_str(),
                    "cwd" | "workdir" | "working_directory" | "workspaceRoot" | "path" | "uri"
                );
                (is_path
                    && child.as_str().is_some_and(|candidate| {
                        let candidate = candidate.strip_prefix("file://").unwrap_or(candidate);
                        same_or_nested_directory(candidate, root)
                    }))
                    || has_project_path(child, root)
            }),
            Value::Array(items) => items.iter().any(|child| has_project_path(child, root)),
            Value::String(candidate) => same_or_nested_directory(candidate, root),
            _ => false,
        }
    }
    [
        "env",
        "environment",
        "project",
        "workspace",
        "repository",
        "repo",
    ]
    .iter()
    .filter_map(|key| thread.get(key))
    .any(|value| has_project_path(value, root))
}

fn amp_thread_has_project_path(thread: &Value) -> bool {
    match thread {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            matches!(
                key.as_str(),
                "cwd" | "workdir" | "working_directory" | "workspaceRoot" | "path" | "uri"
            ) && value.is_string()
                || amp_thread_has_project_path(value)
        }),
        Value::Array(items) => items.iter().any(amp_thread_has_project_path),
        _ => false,
    }
}

/// Match Codex only on a structured working-directory field. Arbitrary
/// transcript text could mention a project path while working elsewhere.
#[cfg(test)]
fn codex_rollout_matches_root(transcript: &str, root: &Path) -> bool {
    transcript
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|value| contains_matching_working_directory(&value, root))
}

/// Gemini CLI v1 stores a SHA-256 `projectHash` in its session header rather
/// than a working directory. Its current implementation hashes the project
/// root string verbatim, which gives us a directory-safe match without
/// examining prompt or tool text.
fn gemini_session_matches_root(transcript: &str, root: &Path) -> bool {
    let expected = hex::encode(Sha256::digest(root.to_string_lossy().as_bytes()));
    transcript
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|value| value.get("projectHash").and_then(Value::as_str) == Some(expected.as_str()))
}

#[cfg(test)]
fn contains_matching_working_directory(value: &Value, root: &Path) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            if matches!(key.as_str(), "cwd" | "workdir" | "working_directory")
                && let Some(candidate) = value.as_str()
            {
                return same_or_nested_directory(candidate, root);
            }
            contains_matching_working_directory(value, root)
        }),
        Value::Array(values) => values
            .iter()
            .any(|value| contains_matching_working_directory(value, root)),
        _ => false,
    }
}

/// Whether a session folder belongs to this project or one of its worktrees.
pub(crate) fn in_checkout(candidate: &str, root: &Path, worktrees: &[PathBuf]) -> bool {
    same_or_nested_directory(candidate, root)
        || worktrees
            .iter()
            .any(|worktree| same_or_nested_directory(candidate, worktree))
}

fn same_or_nested_directory(candidate: &str, root: &Path) -> bool {
    let candidate = Path::new(candidate);
    candidate.strip_prefix(root).is_ok()
        && candidate
            .ancestors()
            .take_while(|path| *path != root)
            .all(|path| !path.join(".git").exists() && !state::is_tracked(path))
}

fn file_modified_millis(path: &Path) -> io::Result<i64> {
    let modified = fs::metadata(path)?.modified().map_err(io::Error::other)?;
    modified
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)
        .and_then(|value| i64::try_from(value.as_millis()).map_err(io::Error::other))
}

pub fn cmd_observe(
    repo: &Path,
    since_ms: Option<i64>,
    interval_seconds: Option<u64>,
) -> io::Result<()> {
    if let Some(interval) = interval_seconds {
        println!(
            "Observing derived git/worktree activity every {interval}s. Press Ctrl-C to stop."
        );
        loop {
            if let Err(error) = collect_git_evidence(repo, since_ms) {
                eprintln!("Git observation failed: {error}");
            }
            std::thread::sleep(std::time::Duration::from_secs(interval));
        }
    }
    collect_git_evidence(repo, since_ms)
}

/// Attribution inputs for observed git commits.  Loaded once per observation
/// run so every commit is attributed deterministically from the same snapshot.
struct GitAttribution {
    agent_commit_times: Vec<i64>,
    transcript_times: Vec<i64>,
}

fn load_git_attribution(root: &Path) -> io::Result<GitAttribution> {
    let mut agent_commit_times = Vec::new();
    let mut transcript_times = Vec::new();
    if let Some(database) = state::open_event_store_readonly(root)? {
        let mut statement = database
            .prepare("SELECT occurred_at_ms, payload_json FROM normalized_events")
            .map_err(|error| io::Error::other(format!("read event store: {error}")))?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| io::Error::other(format!("query event store: {error}")))?;
        for row in rows {
            let (occurred_at, payload) =
                row.map_err(|error| io::Error::other(format!("read event row: {error}")))?;
            let payload: Value = serde_json::from_str(&payload).unwrap_or_default();
            let kind = payload.get("kind").and_then(Value::as_str).unwrap_or("");
            let role = payload.get("role").and_then(Value::as_str).unwrap_or("");
            let source = payload.get("source").and_then(Value::as_str).unwrap_or("");
            if kind == "GitCommit" && role == "Agent" {
                agent_commit_times.push(occurred_at);
            } else if kind != "GitCommit" && source != "ManualCli" {
                transcript_times.push(occurred_at);
            }
        }
    }
    Ok(GitAttribution {
        agent_commit_times,
        transcript_times,
    })
}

/// Correlation window for matching an observed commit to an agent commit
/// recorded in the transcript.  Five minutes tolerates clock skew between the
/// tool call and the git commit timestamp.
const COMMIT_CORRELATION_WINDOW_MILLIS: i64 = 5 * 60 * 1000;

/// Window within which transcript data is considered to "cover" a commit time.
/// A commit inside a covered window with no matching agent commit may be
/// labelled human; outside it, attribution stays unknown.
const TRANSCRIPT_COVERAGE_WINDOW_MILLIS: i64 = 30 * 60 * 1000;

/// Attribute an observed commit.  Only a commit that matches an agent commit
/// recorded in the transcript is agent; a commit inside covered transcript data
/// with no matching agent commit may be human; everything else (including the
/// initial observation) is unknown, never human by default.
fn attribute_commit(commit_time: i64, attribution: &GitAttribution) -> hackai_schema::ActorRole {
    if attribution
        .agent_commit_times
        .iter()
        .any(|t| (t - commit_time).abs() <= COMMIT_CORRELATION_WINDOW_MILLIS)
    {
        return hackai_schema::ActorRole::Agent;
    }
    if attribution
        .transcript_times
        .iter()
        .any(|t| (t - commit_time).abs() <= TRANSCRIPT_COVERAGE_WINDOW_MILLIS)
    {
        return hackai_schema::ActorRole::Human;
    }
    hackai_schema::ActorRole::Unknown
}

fn collect_git_evidence(repo: &Path, since_ms: Option<i64>) -> io::Result<()> {
    let root = state::root(repo)?;
    let now_ms = now_unix_millis()?;
    let cursor = read_git_cursor(&root)?;
    // An overlap makes a crashed cursor update harmless; event ids are stable
    // and SQLite ignores the duplicate commit records.
    let default_since = now_ms.saturating_sub(7 * 24 * 60 * 60 * 1000);
    let since = since_ms
        .or(cursor)
        .unwrap_or(default_since)
        .saturating_sub(1_000);
    let commits = hackai_gitx::commits_since(&root, since).map_err(io::Error::other)?;
    let worktree = hackai_gitx::working_tree_summary(&root).map_err(io::Error::other)?;
    let project = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("project")
        .to_owned();
    let attribution = load_git_attribution(&root)?;

    let mut events = Vec::with_capacity(commits.len() + usize::from(!worktree.is_clean()));
    for commit in commits {
        let tree_digest = hex::encode(Sha256::digest(commit.tree.as_bytes()));
        let tree = hackai_schema::GitTreeHash::parse(tree_digest).map_err(io::Error::other)?;
        let event = hackai_schema::NormalizedEvent {
            schema_version: 1,
            id: hackai_schema::EventId(format!("git-commit-{}", commit.sha.0)),
            occurred_at: hackai_schema::UnixMillis(commit.committed_at_millis),
            kind: hackai_schema::EventKind::GitCommit,
            role: attribute_commit(commit.committed_at_millis, &attribution),
            source: hackai_schema::EventSource::ManualCli,
            project: project.clone(),
            session: "git-local".to_owned(),
            rel_path: None::<String>,
            prompt: None,
            tool: None,
            change: Some(hackai_schema::ChangeFeatures {
                human_added: commit.lines_added,
                human_deleted: commit.lines_deleted,
                agent_added: 0,
                agent_deleted: 0,
                hunk_hashes: Vec::new(),
            }),
            commit: Some(hackai_schema::CommitEvidence {
                sha: commit.sha,
                tree,
            }),
        };
        // The file count is intentionally encoded only in an opaque, derived
        // event id suffix; consumers use line totals and never receive paths.
        let mut value = serde_json::to_value(event).map_err(io::Error::other)?;
        if let Some(change) = value
            .get_mut("change")
            .and_then(serde_json::Value::as_object_mut)
        {
            change.insert(
                "files_changed".to_owned(),
                serde_json::json!(commit.files_changed),
            );
        }
        events.push(value);
    }

    if !worktree.is_clean() {
        let fingerprint_input = format!(
            "{}:{}:{}:{}:{}",
            worktree
                .head
                .as_ref()
                .map_or("none", |head| head.0.as_str()),
            worktree.files_changed,
            worktree.lines_added,
            worktree.lines_deleted,
            worktree.untracked_files
        );
        let fingerprint = hex::encode(Sha256::digest(fingerprint_input.as_bytes()));
        let event = hackai_schema::NormalizedEvent {
            schema_version: 1,
            id: hackai_schema::EventId(format!("worktree-{fingerprint}")),
            occurred_at: hackai_schema::UnixMillis(now_ms),
            kind: hackai_schema::EventKind::HumanEdit,
            // A dirty worktree is only a candidate observation: it carries no
            // human line credit until positively attributed to a human.
            role: hackai_schema::ActorRole::Unknown,
            source: hackai_schema::EventSource::ManualCli,
            project,
            session: "worktree-poll".to_owned(),
            rel_path: None::<String>,
            prompt: None,
            tool: None,
            change: Some(hackai_schema::ChangeFeatures {
                human_added: worktree.lines_added,
                human_deleted: worktree.lines_deleted,
                agent_added: 0,
                agent_deleted: 0,
                hunk_hashes: Vec::new(),
            }),
            commit: None,
        };
        let mut value = serde_json::to_value(event).map_err(io::Error::other)?;
        if let Some(change) = value
            .get_mut("change")
            .and_then(serde_json::Value::as_object_mut)
        {
            change.insert(
                "files_changed".to_owned(),
                serde_json::json!(worktree.files_changed),
            );
            change.insert(
                "untracked_files".to_owned(),
                serde_json::json!(worktree.untracked_files),
            );
            change.insert("candidate_only".to_owned(), serde_json::json!(true));
        }
        events.push(value);
    }

    let stored = state::append_normalized_events(&root, &events)?;
    write_git_cursor(&root, now_ms)?;
    state::audit(&root, "observe")?;
    println!(
        "Recorded {stored} derived git event(s): {} commit(s), worktree {}. No paths, code, messages, or author data were stored.",
        events
            .iter()
            .filter(|event| event.get("kind") == Some(&serde_json::json!("GitCommit")))
            .count(),
        if worktree.is_clean() {
            "clean"
        } else {
            "changed (candidate only)"
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_tokens_after_pause_do_not_replace_earlier_sample() {
        let usage = codex_token_usage(
            r#"
{"type":"session_meta","timestamp":100,"payload":{"id":"synthetic"}}
{"type":"event_msg","timestamp":200,"payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":9}}}}
{"type":"event_msg","timestamp":400,"payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":900,"output_tokens":99}}}}
"#,
            "fallback",
            &[(250, 350)],
        );
        assert_eq!(usage.map(|sample| sample.input_tokens), Some(100));
    }

    #[test]
    fn codex_token_usage_uses_latest_cumulative_counter() {
        let usage = codex_token_usage(
            r#"
{"type":"session_meta","payload":{"id":"opaque-session"}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":100,"output_tokens":9}}}}
{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":120,"output_tokens":12},"last_token_usage":{"input_tokens":30,"output_tokens":3}}}}
{"type":"event_msg","payload":{"type":"token_count","info":null}}
"#,
            "file-fallback",
            &[],
        );
        assert_eq!(
            usage
                .as_ref()
                .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((120, 12))
        );
        assert_eq!(
            usage.as_ref().map(|usage| usage.session_digest.len()),
            Some(64)
        );
        assert!(
            codex_token_usage(
                r#"{"type":"event_msg","payload":{"type":"token_count","info":null}}"#,
                "fallback",
                &[]
            )
            .is_none()
        );
    }

    #[test]
    fn attribute_commit_matches_agent_commit() {
        let attribution = GitAttribution {
            agent_commit_times: vec![1_000_000],
            transcript_times: Vec::new(),
        };
        assert_eq!(
            attribute_commit(1_000_000, &attribution),
            hackai_schema::ActorRole::Agent
        );
    }

    #[test]
    fn attribute_commit_human_when_covered_without_agent_match() {
        let attribution = GitAttribution {
            agent_commit_times: Vec::new(),
            transcript_times: vec![1_000_000],
        };
        assert_eq!(
            attribute_commit(1_000_000, &attribution),
            hackai_schema::ActorRole::Human
        );
    }

    #[test]
    fn attribute_commit_defaults_to_unknown() {
        let attribution = GitAttribution {
            agent_commit_times: Vec::new(),
            transcript_times: Vec::new(),
        };
        assert_eq!(
            attribute_commit(1_000_000, &attribution),
            hackai_schema::ActorRole::Unknown
        );
    }

    #[test]
    fn attribute_commit_outside_correlation_window_is_not_agent() {
        let attribution = GitAttribution {
            agent_commit_times: vec![1_000_000],
            transcript_times: Vec::new(),
        };
        // Ten minutes away: outside the five-minute correlation window.
        assert_eq!(
            attribute_commit(1_000_000 + 600_000, &attribution),
            hackai_schema::ActorRole::Unknown
        );
    }

    #[test]
    fn codex_history_requires_a_structured_working_directory() {
        let root = Path::new("/work/hackai");
        assert!(codex_rollout_matches_root(
            r#"{"type":"turn_context","payload":{"cwd":"/work/hackai"}}"#,
            root
        ));
        assert!(!codex_rollout_matches_root(
            r#"{"type":"response_item","payload":{"text":"cd /work/hackai"}}"#,
            root
        ));
    }

    #[test]
    fn gemini_history_matches_the_project_hash() {
        let root = Path::new("/work/hackai");
        let hash = hex::encode(Sha256::digest(b"/work/hackai"));
        assert!(gemini_session_matches_root(
            &format!(r#"{{"projectHash":"{hash}","kind":"main"}}"#),
            root
        ));
        assert!(!gemini_session_matches_root(
            r#"{"projectHash":"other","kind":"main"}"#,
            root
        ));
    }
}

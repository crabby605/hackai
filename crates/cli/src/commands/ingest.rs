use crate::{TranscriptHarness, processor, state};
use hackai_parser::{
    claude_token_usage, codex_token_usage, gemini_token_usage, opencode_sqlite_token_usage,
    parse_aider_markdown, parse_amp_export, parse_claude_jsonl, parse_codex_jsonl,
    parse_copilot_jsonl, parse_gemini_jsonl, parse_kimi_code_jsonl, parse_opencode_jsonl,
    parse_opencode_sqlite_for_directory, parse_qwen_code_jsonl, parse_z_code_jsonl,
};
use hackai_schema::UnixMillis;
use hackai_scorer::TimeAccountingConfig;
use std::{io, path::Path};

pub fn cmd_ingest(
    repo: &Path,
    harness: TranscriptHarness,
    source: &Path,
    session: String,
    session_started_ms: Option<i64>,
) -> io::Result<usize> {
    let root = state::root(repo)?;
    if state::tracking_paused(&root)? {
        println!("Collection paused.");
        return Ok(0);
    }
    let project = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("project")
        .to_owned();
    let events = match harness {
        TranscriptHarness::Claude => {
            let transcript = state::read_transcript_file(source)?;
            if state::feedback_enabled(&root) {
                state::save_claude_session_title(&root, &session, &transcript)?;
            }
            let events = parse_claude_jsonl(&transcript, project, None::<String>, session.clone());
            if events.is_ok()
                && let Some(usage) =
                    claude_token_usage(&transcript, &session, &state::pause_windows(&root)?)
            {
                state::save_token_usage(&root, vec![usage])?;
            }
            events
        }
        TranscriptHarness::Codex => {
            let transcript = state::read_transcript_file(source)?;
            let events = parse_codex_jsonl(&transcript, project, None::<String>, session.clone());
            if events.is_ok()
                && let Some(usage) =
                    codex_token_usage(&transcript, &session, &state::pause_windows(&root)?)
            {
                state::save_token_usage(&root, vec![usage])?;
            }
            events
        }
        TranscriptHarness::Gemini => {
            let transcript = state::read_transcript_file(source)?;
            let events = parse_gemini_jsonl(&transcript, project, None::<String>, session.clone());
            if events.is_ok() {
                let usage =
                    gemini_token_usage(&transcript, &session, &state::pause_windows(&root)?);
                state::save_token_usage(&root, usage)?;
            }
            events
        }
        TranscriptHarness::Opencode if source.extension().is_some_and(|ext| ext == "db") => {
            let events = parse_opencode_sqlite_for_directory(
                source,
                &root,
                project,
                None::<String>,
                session,
            );
            if events.is_ok() {
                let usage =
                    opencode_sqlite_token_usage(source, &root, &state::pause_windows(&root)?)
                        .map_err(io::Error::other)?;
                state::save_token_usage(&root, usage)?;
            }
            events
        }
        TranscriptHarness::Opencode => parse_opencode_jsonl(
            &state::read_transcript_file(source)?,
            project,
            None::<String>,
            session,
        ),
        TranscriptHarness::Aider => {
            let started_at = session_started_ms.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "--session-started-ms is required for Aider history",
                )
            })?;
            Ok(parse_aider_markdown(
                &state::read_transcript_file(source)?,
                UnixMillis(started_at),
                project,
                None::<String>,
                session,
            ))
        }
        TranscriptHarness::QwenCode => parse_qwen_code_jsonl(
            &state::read_transcript_file(source)?,
            project,
            None::<String>,
            session,
        ),
        TranscriptHarness::KimiCode => parse_kimi_code_jsonl(
            &state::read_transcript_file(source)?,
            project,
            None::<String>,
            session,
        ),
        TranscriptHarness::ZCode => parse_z_code_jsonl(
            &state::read_transcript_file(source)?,
            project,
            None::<String>,
            session,
        ),
        TranscriptHarness::Copilot => parse_copilot_jsonl(
            &state::read_transcript_file(source)?,
            project,
            None::<String>,
            session,
        ),
        TranscriptHarness::Amp => {
            let transcript = state::read_transcript_file(source)?;
            if state::feedback_enabled(&root)
                && let Ok(thread) = serde_json::from_str::<serde_json::Value>(&transcript)
                && let Some(title) = thread.get("title").and_then(serde_json::Value::as_str)
            {
                let id = thread
                    .get("id")
                    .or_else(|| thread.get("threadId"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(&session);
                state::save_session_title(&root, id, title)?;
            }
            parse_amp_export(&transcript, project, None::<String>, session)
        }
    }
    .map_err(io::Error::other)?;
    let values = events
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)?;
    let stored = state::append_normalized_events(&root, &values)?;
    let accounting = hackai_scorer::account_time(&events, TimeAccountingConfig::default());
    let processed = processor::process_and_write(&root)?;
    state::audit(&root, "ingest")?;
    if stored > 0 {
        println!(
            "Stored {stored} normalized event(s). Credited: {} ms. Recorded: {} ms (human {} ms, agent {} ms). Derived {} dialogue turn(s) across {} episode(s).",
            accounting.credited_millis,
            accounting.union_millis,
            accounting.human_active_millis,
            accounting.agent_attended_millis,
            processed.dialogue_turns.len(),
            processed.episodes.len(),
        );
    }
    Ok(stored)
}

pub fn cmd_watch(
    repo: &Path,
    harness: TranscriptHarness,
    source: &Path,
    session: String,
    session_started_ms: Option<i64>,
    interval_seconds: u64,
) -> io::Result<()> {
    let display_source = state::safe_terminal(&source.display().to_string());
    println!(
        "Watching {} every {interval_seconds}s. Press Ctrl-C to stop.",
        display_source
    );
    loop {
        match cmd_ingest(repo, harness, source, session.clone(), session_started_ms) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                eprintln!("Waiting for {display_source}");
            }
            Err(error) => eprintln!("Ingest failed: {error}"),
        }
        std::thread::sleep(std::time::Duration::from_secs(interval_seconds));
    }
}

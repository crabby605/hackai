#![forbid(unsafe_code)]
//! Claude Code JSONL feature extractor. Input text never appears in output.
use hackai_schema::{
    ActorRole, EventKind, EventSource, NormalizedEvent, PromptFeatures, ToolClass, ToolFeatures,
    UnixMillis,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufRead, BufReader},
    path::Path,
};

/// Hard input bounds prevent a hostile or corrupted transcript from consuming
/// unbounded memory before features are extracted.
pub const MAX_JSONL_RECORDS: usize = 100_000;
// Codex can legitimately emit a single large JSONL record when a tool has a
// sizeable result. Eight MiB remains a firm hostile-input bound while
// accepting current real-world rollouts (the largest observed one was 4.8
// MiB).
pub const MAX_JSONL_LINE_BYTES: usize = 8 * 1_024 * 1_024;
/// A single session can grow for months. Bound its records separately instead
/// of rejecting it solely because the file is large.
const MAX_FILE_RECORDS: usize = 2_000_000;

fn report_skipped(records: usize) {
    if records > 0 {
        eprintln!("Skipped {records} unreadable transcript record(s); imported the rest.");
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("invalid JSONL record at line {line}: {source}")]
    Json {
        line: usize,
        #[source]
        source: serde_json::Error,
    },
    #[error("record at line {0} has no timestamp")]
    MissingTime(usize),
    #[error("transcript exceeds the {MAX_JSONL_RECORDS}-record limit")]
    TooManyRecords,
    #[error("record at line {line} exceeds the {MAX_JSONL_LINE_BYTES}-byte limit")]
    LineTooLong { line: usize },
    #[error("could not read OpenCode database: {0}")]
    OpenCodeDatabase(String),
    #[error("could not read transcript: {0}")]
    TranscriptIo(#[from] io::Error),
    #[error("transcript at line {0} is not valid UTF-8")]
    InvalidUtf8(usize),
}
#[derive(Deserialize)]
struct ClaudeLine {
    #[serde(rename = "type")]
    entry_type: Option<String>,
    timestamp: Option<Value>,
    role: Option<String>,
    #[serde(default)]
    message: Option<ClaudeMessage>,
}
#[derive(Deserialize)]
struct ClaudeMessage {
    role: Option<String>,
    #[serde(default)]
    content: Option<Value>,
}

fn parse_timestamp(value: Option<Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64(),
        Value::String(value) => value
            .parse::<i64>()
            .ok()
            .or_else(|| parse_rfc3339_millis(&value)),
        _ => None,
    }
}

/// Parse the RFC3339 timestamps emitted by Claude Code without retaining the
/// original value. Claude currently emits UTC timestamps, but offsets are
/// accepted so imported transcripts remain usable.
fn parse_rfc3339_millis(value: &str) -> Option<i64> {
    let bytes = value.as_bytes();
    if bytes.len() < 20 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = value.get(0..4)?.parse::<i64>().ok()?;
    let month = value.get(5..7)?.parse::<u32>().ok()?;
    let day = value.get(8..10)?.parse::<u32>().ok()?;
    let separator = *bytes.get(10)?;
    if separator != b'T' && separator != b't' && separator != b' ' {
        return None;
    }
    let hour = value.get(11..13)?.parse::<i64>().ok()?;
    let minute = value.get(14..16)?.parse::<i64>().ok()?;
    let second = value.get(17..19)?.parse::<i64>().ok()?;
    let leap_year =
        year.rem_euclid(4) == 0 && (year.rem_euclid(100) != 0 || year.rem_euclid(400) == 0);
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap_year => 29,
        2 => 28,
        _ => return None,
    };
    if bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
        || !(1..=12).contains(&month)
        || day == 0
        || day > days_in_month
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut index = 19;
    let mut millis = 0_i64;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        let fraction = value.get(start..index)?;
        if fraction.is_empty() {
            return None;
        }
        let digits = fraction.as_bytes();
        for position in 0..3 {
            millis = millis.saturating_mul(10)
                + digits
                    .get(position)
                    .map_or(0, |digit| i64::from(digit - b'0'));
        }
    }
    let offset_seconds = match bytes.get(index).copied()? {
        b'Z' | b'z' if index + 1 == bytes.len() => 0,
        sign @ (b'+' | b'-') if index + 6 == bytes.len() && bytes.get(index + 3) == Some(&b':') => {
            let offset_hour = value.get(index + 1..index + 3)?.parse::<i64>().ok()?;
            let offset_minute = value.get(index + 4..index + 6)?.parse::<i64>().ok()?;
            if offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            let seconds = offset_hour * 3_600 + offset_minute * 60;
            if sign == b'+' { seconds } else { -seconds }
        }
        _ => return None,
    };
    let adjusted_year = year - i64::from(month <= 2);
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = i64::from(month) + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days_since_epoch = era * 146_097 + day_of_era - 719_468;
    days_since_epoch
        .checked_mul(86_400_000)?
        .checked_add((hour * 3_600 + minute * 60 + second - offset_seconds) * 1_000)?
        .checked_add(millis)
}

fn content_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn role(record: &ClaudeLine) -> Option<&str> {
    record
        .role
        .as_deref()
        .or_else(|| record.message.as_ref()?.role.as_deref())
}

fn normalized_role(value: Option<&str>) -> Option<ActorRole> {
    match value?.to_ascii_lowercase().as_str() {
        "assistant" | "agent" => Some(ActorRole::Agent),
        "user" | "human" => Some(ActorRole::Human),
        _ => None,
    }
}

/// Claude's `user` envelope is also used to deliver a tool result back to the
/// model.  It is not a human prompt.  Looking at the content-block type avoids
/// incorrectly granting presence credit for those harness-generated records.
fn has_content_block_type(content: Option<&Value>, expected: &str) -> bool {
    match content {
        Some(Value::Array(blocks)) => blocks.iter().any(|block| {
            block
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.eq_ignore_ascii_case(expected))
        }),
        Some(Value::Object(block)) => block
            .get("type")
            .and_then(Value::as_str)
            .is_some_and(|kind| kind.eq_ignore_ascii_case(expected)),
        _ => false,
    }
}

fn content_blocks<'a>(content: Option<&'a Value>, expected: &str) -> Vec<&'a Value> {
    match content {
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| {
                block
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind.eq_ignore_ascii_case(expected))
            })
            .collect(),
        Some(value @ Value::Object(_))
            if value
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.eq_ignore_ascii_case(expected)) =>
        {
            vec![value]
        }
        _ => Vec::new(),
    }
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    haystack
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case(needle))
}

/// Removes values that are unstable or identifying while retaining the error's
/// type and message shape. Raw tool output never leaves this crate.
pub fn normalize_error_signature(output: &str) -> Option<String> {
    let lower = output.to_ascii_lowercase();
    let signals = [
        "error",
        "failed",
        "failure",
        "exception",
        "panic",
        "cannot",
        "undefined",
    ];
    if !signals.iter().any(|signal| contains_word(&lower, signal)) {
        return None;
    }
    let mut normalized = String::with_capacity(lower.len().min(256));
    let mut number = false;
    let mut skipped_path = false;
    for ch in lower.chars().take(4096) {
        if ch.is_ascii_digit() {
            if !number {
                normalized.push('#');
                number = true;
            }
            continue;
        }
        number = false;
        if ch == '/' || ch == '\\' {
            if !skipped_path {
                normalized.push_str("<path>");
                skipped_path = true;
            }
            continue;
        }
        if skipped_path {
            if ch.is_whitespace() {
                skipped_path = false;
                normalized.push(' ');
            }
            continue;
        }
        if ch.is_ascii_alphabetic() || ch.is_ascii_punctuation() || ch.is_whitespace() {
            normalized.push(ch);
        }
    }
    let normalized = normalized.split_whitespace().collect::<Vec<_>>().join(" ");
    (!normalized.is_empty()).then_some(normalized)
}

fn signature_hash(output: &str) -> Option<hackai_schema::ErrorSignatureHash> {
    let normalized = normalize_error_signature(output)?;
    let digest = hex::encode(Sha256::digest(normalized.as_bytes()));
    hackai_schema::ErrorSignatureHash::parse(digest).ok()
}

fn classify_tool(content: &str) -> ToolClass {
    let value = content.to_ascii_lowercase();
    if ["test", "jest", "vitest", "cargo test", "pytest"]
        .iter()
        .any(|needle| value.contains(needle))
    {
        ToolClass::Test
    } else if ["lint", "clippy", "eslint"]
        .iter()
        .any(|needle| value.contains(needle))
    {
        ToolClass::Lint
    } else if ["build", "compile", "tsc"]
        .iter()
        .any(|needle| value.contains(needle))
    {
        ToolClass::Build
    } else if [
        "debug", "gdb", "lldb", "profile", "bisect", "--help", " man ",
    ]
    .iter()
    .any(|needle| value.contains(needle))
    {
        ToolClass::Debug
    } else if ["run", "start", "serve"]
        .iter()
        .any(|needle| value.contains(needle))
    {
        ToolClass::Run
    } else if ["bash", "sh", "zsh"]
        .iter()
        .any(|needle| value == *needle || value.starts_with(needle))
    {
        ToolClass::Shell
    } else if [
        "edit",
        "multi_edit",
        "multiedit",
        "notebook_edit",
        "notebookedit",
        "write",
    ]
    .iter()
    .any(|needle| value == *needle)
    {
        // Claude's file-write tools are accounting events: they prove a write
        // happened, distinct from the generic `Other` catch-all.
        ToolClass::FileWrite
    } else {
        ToolClass::Other
    }
}

fn low_entropy(output: &str) -> bool {
    let compact = output.split_whitespace().collect::<String>();
    compact.len() < 12
        || compact
            .chars()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            < 4
}

fn is_hypothesis_prompt(content: &str) -> bool {
    let value = content.to_ascii_lowercase();
    ([
        "because",
        "maybe",
        "likely",
        "hypothesis",
        "repro",
        "line ",
        "file ",
        "src/",
    ]
    .iter()
    .any(|needle| value.contains(needle)))
        && !matches!(value.trim(), "continue" | "fix it" | "try again")
}

fn is_fullcaps_prompt(content: &str) -> bool {
    hackai_scorer::assess_fullcaps(content, std::iter::empty::<&str>()).is_fullcaps
}

/// Claude Code may write more than one assistant record for the same API
/// response. Keep its final counts once, including cached input.
pub fn claude_token_usage(
    transcript: &str,
    fallback_session: &str,
    pauses: &[(i64, i64)],
) -> Option<hackai_schema::SessionTokenUsage> {
    let mut session = fallback_session.to_owned();
    let mut messages = std::collections::HashMap::<String, (u64, u64, bool)>::new();
    for line in transcript.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let message = &record["message"];
        if record["type"] != "assistant" || message["role"] != "assistant" {
            continue;
        }
        let Some(id) = message["id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if let Some(id) = record["sessionId"].as_str().filter(|id| !id.is_empty()) {
            session = id.to_owned();
        }
        let timestamp = parse_timestamp(record.get("timestamp").cloned());
        let excluded = !pauses.is_empty()
            && timestamp.is_none_or(|time| {
                pauses
                    .iter()
                    .any(|&(start, end)| start <= time && time < end)
            });
        let entry = messages.entry(id.to_owned()).or_default();
        entry.2 |= excluded;
        let usage = &message["usage"];
        if let (Some(input), Some(output)) = (
            usage["input_tokens"].as_u64(),
            usage["output_tokens"].as_u64(),
        ) {
            let input = input
                .saturating_add(
                    usage["cache_creation_input_tokens"]
                        .as_u64()
                        .unwrap_or_default(),
                )
                .saturating_add(
                    usage["cache_read_input_tokens"]
                        .as_u64()
                        .unwrap_or_default(),
                );
            entry.0 = entry.0.max(input);
            entry.1 = entry.1.max(output);
        }
    }
    let mut input_tokens = 0_u64;
    let mut output_tokens = 0_u64;
    for (input, output, excluded) in messages.into_values() {
        if !excluded {
            input_tokens = input_tokens.saturating_add(input);
            output_tokens = output_tokens.saturating_add(output);
        }
    }
    (input_tokens > 0 || output_tokens > 0).then(|| hackai_schema::SessionTokenUsage {
        session_digest: hex::encode(Sha256::digest(format!("claude:{session}").as_bytes())),
        input_tokens,
        output_tokens,
    })
}

pub fn parse_claude_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let mut parsed = Vec::new();
    let mut skipped = 0_usize;
    let mut record_count = 0_usize;
    for (index, line) in jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            skipped += 1;
            continue;
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_FILE_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        let record: ClaudeLine = match serde_json::from_str(line) {
            Ok(record) => record,
            // One damaged record must not hide the rest of the session.
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        // Claude has several non-conversation envelope types (summary,
        // snapshots, queue operations, and system records).  They do not map
        // to a normalized event without inventing a human or agent action.
        // Unknown future types take this same safe path.
        let envelope_role = normalized_role(role(&record));
        let known_message_type = record
            .entry_type
            .as_deref()
            .is_none_or(|kind| matches!(kind.to_ascii_lowercase().as_str(), "user" | "assistant"));
        let Some(role) = envelope_role.filter(|_| known_message_type) else {
            continue;
        };
        let Some(time) = parse_timestamp(record.timestamp) else {
            skipped += 1;
            continue;
        };
        let content_value = record
            .message
            .as_ref()
            .and_then(|message| message.content.as_ref());
        let content = content_text(content_value);
        let base_id = format!("claude-{session}-{index}");

        if role == ActorRole::Human && !has_content_block_type(content_value, "tool_result") {
            parsed.push(NormalizedEvent {
                schema_version: 1,
                id: hackai_schema::EventId(base_id),
                occurred_at: UnixMillis(time),
                kind: EventKind::PromptSubmitted,
                role,
                source: EventSource::ClaudeCode,
                project: project.clone(),
                session: session.clone(),
                rel_path: rel_path.clone(),
                prompt: Some(PromptFeatures {
                    char_len: content.chars().count().try_into().unwrap_or(u32::MAX),
                    has_attachment: false,
                    has_code_fence: content.contains("```"),
                    fullcaps: is_fullcaps_prompt(&content),
                    is_approval: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "yes" | "y" | "approve" | "approved"
                    ),
                    is_hypothesis: is_hypothesis_prompt(&content),
                    is_low_effort: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "continue" | "fix it" | "try again" | "go on"
                    ),
                }),
                tool: None,
                change: None,
                commit: None,
            });
            continue;
        }

        let tool_results = content_blocks(content_value, "tool_result");
        if !tool_results.is_empty() {
            for (tool_index, block) in tool_results.iter().enumerate() {
                let output = value_text(block);
                let is_error = block
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                parsed.push(NormalizedEvent {
                    schema_version: 1,
                    id: hackai_schema::EventId(format!("{base_id}-result-{tool_index}")),
                    occurred_at: UnixMillis(time),
                    kind: EventKind::ToolFinished,
                    role: ActorRole::Agent,
                    source: EventSource::ClaudeCode,
                    project: project.clone(),
                    session: session.clone(),
                    rel_path: rel_path.clone(),
                    prompt: None,
                    tool: Some(ToolFeatures {
                        class: ToolClass::Other,
                        started_at: UnixMillis(time),
                        finished_at: Some(UnixMillis(time)),
                        exit_code: None,
                        error_signature: if is_error {
                            signature_hash(&output).or_else(|| signature_hash("tool error"))
                        } else {
                            signature_hash(&output)
                        },
                        is_steering: false,
                        output_low_entropy: low_entropy(&output),
                    }),
                    change: None,
                    commit: None,
                });
            }
            continue;
        }

        let tool_uses = content_blocks(content_value, "tool_use");
        if !tool_uses.is_empty() {
            for (tool_index, block) in tool_uses.iter().enumerate() {
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let class = classify_tool(name);
                parsed.push(NormalizedEvent {
                    schema_version: 1,
                    id: hackai_schema::EventId(format!("{base_id}-call-{tool_index}")),
                    occurred_at: UnixMillis(time),
                    kind: EventKind::ToolStarted,
                    role: ActorRole::Agent,
                    source: EventSource::ClaudeCode,
                    project: project.clone(),
                    session: session.clone(),
                    rel_path: rel_path.clone(),
                    prompt: None,
                    tool: Some(ToolFeatures {
                        class,
                        started_at: UnixMillis(time),
                        finished_at: None,
                        exit_code: None,
                        error_signature: None,
                        is_steering: matches!(class, ToolClass::Debug),
                        output_low_entropy: false,
                    }),
                    change: None,
                    commit: None,
                });
                // Recognize an agent-driven git commit from the tool input
                // transiently: record that the agent committed at this time
                // without persisting the raw command, SHA, or any paths.
                let is_git_commit = name == "Bash"
                    && block
                        .get("input")
                        .and_then(|input| input.get("command").and_then(Value::as_str))
                        .is_some_and(|command| command.contains("git commit"));
                if is_git_commit {
                    parsed.push(NormalizedEvent {
                        schema_version: 1,
                        id: hackai_schema::EventId(format!("{base_id}-gitcommit-{tool_index}")),
                        occurred_at: UnixMillis(time),
                        kind: EventKind::GitCommit,
                        role: ActorRole::Agent,
                        source: EventSource::ClaudeCode,
                        project: project.clone(),
                        session: session.clone(),
                        rel_path: rel_path.clone(),
                        prompt: None,
                        tool: None,
                        change: None,
                        commit: None,
                    });
                }
            }
            continue;
        }

        // A plain assistant reply is useful for dialogue ordering, but its
        // prose is not objective proof that a tool ran.  Keep only an
        // annotation rather than fabricating a successful tool completion.
        parsed.push(NormalizedEvent {
            schema_version: 1,
            id: hackai_schema::EventId(base_id),
            occurred_at: UnixMillis(time),
            kind: EventKind::Annotation,
            role: ActorRole::Agent,
            source: EventSource::ClaudeCode,
            project: project.clone(),
            session: session.clone(),
            rel_path: rel_path.clone(),
            prompt: None,
            tool: None,
            change: None,
            commit: None,
        });
    }
    report_skipped(skipped);
    Ok(parsed)
}

/// Parse the JSONL formats used by Codex and Gemini. Their on-disk schemas
/// evolve independently, so this deliberately recognizes only user/assistant
/// message records and ignores metadata, compaction, and unknown record types.
/// As with the Claude adapter, text exists only while local features are made.
pub fn parse_harness_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
    source: EventSource,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl_with_sessions(jsonl, project, rel_path, session, source, &[])
}

fn parse_harness_jsonl_with_sessions<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
    source: EventSource,
    sessions: &[Option<String>],
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let mut parsed = Vec::new();
    let mut skipped = 0_usize;
    let mut record_count = 0_usize;
    for (index, line) in jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            skipped += 1;
            continue;
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_FILE_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        let record: Value = match serde_json::from_str(line) {
            Ok(record) => record,
            // One damaged record must not hide the rest of the session.
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let Some(role) = find_role(&record) else {
            continue;
        };
        let Some(time) = find_timestamp(&record) else {
            continue;
        };
        let content = value_text(&record);
        let is_assistant = role == "assistant" || role == "agent";
        let actor_role = if is_assistant {
            ActorRole::Agent
        } else if role == "user" || role == "human" {
            ActorRole::Human
        } else {
            continue;
        };
        parsed.push(NormalizedEvent {
            schema_version: 1,
            id: hackai_schema::EventId(format!("{source:?}-{session}-{index}")),
            occurred_at: UnixMillis(time),
            kind: if is_assistant {
                EventKind::ToolFinished
            } else {
                EventKind::PromptSubmitted
            },
            role: actor_role,
            source,
            project: project.clone(),
            session: sessions
                .get(index)
                .and_then(Clone::clone)
                .unwrap_or_else(|| session.clone()),
            rel_path: rel_path.clone(),
            prompt: (!is_assistant).then_some(PromptFeatures {
                char_len: content.chars().count().try_into().unwrap_or(u32::MAX),
                has_attachment: false,
                has_code_fence: content.contains("```"),
                fullcaps: is_fullcaps_prompt(&content),
                is_approval: matches!(
                    content.trim().to_ascii_lowercase().as_str(),
                    "yes" | "y" | "approve" | "approved"
                ),
                is_hypothesis: is_hypothesis_prompt(&content),
                is_low_effort: matches!(
                    content.trim().to_ascii_lowercase().as_str(),
                    "continue" | "fix it" | "try again" | "go on"
                ),
            }),
            tool: is_assistant.then_some(ToolFeatures {
                class: classify_tool(&content),
                started_at: UnixMillis(time),
                finished_at: Some(UnixMillis(time)),
                exit_code: None,
                error_signature: signature_hash(&content),
                is_steering: matches!(classify_tool(&content), ToolClass::Debug),
                output_low_entropy: low_entropy(&content),
            }),
            change: None,
            commit: None,
        });
    }
    report_skipped(skipped);
    Ok(parsed)
}

fn value_type(value: &Value) -> Option<&str> {
    value
        .get("type")
        .and_then(Value::as_str)
        .or_else(|| value.get("payload").and_then(value_type))
}

fn is_codex_message_type(record_type: &str, payload_type: Option<&str>) -> bool {
    record_type == "response_item"
        || (record_type == "event_msg"
            && payload_type.is_some_and(|kind| {
                matches!(
                    kind,
                    "user_message" | "agent_message" | "assistant_message" | "message"
                )
            }))
}

fn codex_role(record: &Value, record_type: &str, payload_type: Option<&str>) -> Option<ActorRole> {
    normalized_role(find_role(record)).or_else(|| {
        (record_type == "event_msg").then(|| match payload_type? {
            "user_message" => Some(ActorRole::Human),
            "agent_message" | "assistant_message" => Some(ActorRole::Agent),
            _ => None,
        })?
    })
}

fn codex_tool_kind(payload_type: Option<&str>) -> Option<EventKind> {
    match payload_type? {
        "function_call" | "tool_call" | "command_execution" => Some(EventKind::ToolStarted),
        "function_call_output" | "tool_result" | "command_execution_output" => {
            Some(EventKind::ToolFinished)
        }
        _ => None,
    }
}

fn find_named_string<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    match value {
        Value::Object(values) => keys
            .iter()
            .find_map(|key| values.get(*key).and_then(Value::as_str))
            .or_else(|| {
                values
                    .values()
                    .find_map(|value| find_named_string(value, keys))
            }),
        Value::Array(values) => values
            .iter()
            .find_map(|value| find_named_string(value, keys)),
        _ => None,
    }
}

fn find_exit_code(value: &Value) -> Option<i32> {
    match value {
        Value::Object(values) => values
            .get("exit_code")
            .or_else(|| values.get("exitCode"))
            .and_then(Value::as_i64)
            .and_then(|code| i32::try_from(code).ok())
            .or_else(|| values.values().find_map(find_exit_code)),
        Value::Array(values) => values.iter().find_map(find_exit_code),
        _ => None,
    }
}

/// Return the most recent cumulative Codex sample that does not span a pause.
pub fn codex_token_usage(
    transcript: &str,
    fallback_session: &str,
    pauses: &[(i64, i64)],
) -> Option<hackai_schema::SessionTokenUsage> {
    let mut session = fallback_session.to_owned();
    let mut latest = None;
    let mut session_start = None;
    for line in transcript.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let payload = &record["payload"];
        if record["type"] == "session_meta"
            && let Some(id) = payload["id"].as_str()
        {
            session = id.to_owned();
            session_start = parse_timestamp(record.get("timestamp").cloned());
        }
        if record["type"] != "event_msg" || payload["type"] != "token_count" {
            continue;
        }
        if !pauses.is_empty() {
            let Some((start, end)) =
                session_start.zip(parse_timestamp(record.get("timestamp").cloned()))
            else {
                continue;
            };
            if end < start
                || pauses
                    .iter()
                    .any(|&(from, until)| from <= end && start < until)
            {
                continue;
            }
        }
        let usage = &payload["info"]["total_token_usage"];
        if let (Some(input), Some(output)) = (
            usage["input_tokens"].as_u64(),
            usage["output_tokens"].as_u64(),
        ) {
            latest = Some((input, output));
        }
    }
    latest.map(
        |(input_tokens, output_tokens)| hackai_schema::SessionTokenUsage {
            session_digest: hex::encode(<sha2::Sha256 as sha2::Digest>::digest(
                format!("codex:{session}").as_bytes(),
            )),
            input_tokens,
            output_tokens,
        },
    )
}

/// Stream a Codex rollout from disk. Raw records are parsed one at a time and
/// dropped immediately; only derived, privacy-safe events are retained.
pub fn parse_codex_jsonl_file<P: Clone, I: Clone>(
    path: &Path,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let file = File::open(path)?;
    let mut events = Vec::new();
    let mut scan = CodexScan::default();
    for_each_jsonl_record(
        BufReader::new(file),
        |line_number, line, overlong, _terminated| {
            let record = match std::str::from_utf8(line) {
                Ok(record) if !overlong => record,
                _ => {
                    scan.skipped += 1;
                    return Ok(true);
                }
            };
            let parsed = parse_codex_records(
                record,
                project.clone(),
                rel_path.clone(),
                session.clone(),
                &mut scan,
            )?;
            for (mut event, echo) in parsed {
                if events.len() >= MAX_JSONL_RECORDS {
                    return Err(ParseError::TooManyRecords);
                }
                event.id = hackai_schema::EventId(format!(
                    "codex-{session}-{}",
                    line_number.saturating_sub(1)
                ));
                events.push((event, echo));
            }
            Ok(true)
        },
    )?;
    report_skipped(scan.skipped);
    Ok(settle_codex_prompts(events))
}

/// Stream a Codex rollout and look only for structured working-directory
/// metadata. The supplied predicate applies the caller's project-boundary
/// policy without exposing transcript text.
pub fn codex_jsonl_file_matches_directory<F>(
    path: &Path,
    mut matches: F,
) -> Result<bool, ParseError>
where
    F: FnMut(&str) -> bool,
{
    let file = File::open(path)?;
    let mut found = false;
    for_each_jsonl_record(
        BufReader::new(file),
        |_line_number, line, overlong, _terminated| {
            if overlong {
                return Ok(true);
            }
            let Ok(record) = serde_json::from_slice::<Value>(line) else {
                return Ok(true);
            };
            if contains_working_directory(&record, &mut matches) {
                found = true;
            }
            Ok(!found)
        },
    )?;
    Ok(found)
}

/// Return token counts from the last cumulative Codex sample while streaming
/// the source file, avoiding a full transcript allocation.
pub fn codex_token_usage_file(
    path: &Path,
    fallback_session: &str,
    pauses: &[(i64, i64)],
) -> Result<Option<hackai_schema::SessionTokenUsage>, ParseError> {
    let file = File::open(path)?;
    let mut session = fallback_session.to_owned();
    let mut latest = None;
    let mut session_start = None;
    for_each_jsonl_record(
        BufReader::new(file),
        |_line_number, line, overlong, _terminated| {
            if overlong {
                return Ok(true);
            }
            let Ok(record) = serde_json::from_slice::<Value>(line) else {
                return Ok(true);
            };
            let payload = &record["payload"];
            if record["type"] == "session_meta"
                && let Some(id) = payload["id"].as_str()
            {
                session = id.to_owned();
                session_start = parse_timestamp(record.get("timestamp").cloned());
            }
            if record["type"] != "event_msg" || payload["type"] != "token_count" {
                return Ok(true);
            }
            if !pauses.is_empty() {
                let Some((start, end)) =
                    session_start.zip(parse_timestamp(record.get("timestamp").cloned()))
                else {
                    return Ok(true);
                };
                if end < start
                    || pauses
                        .iter()
                        .any(|&(from, until)| from <= end && start < until)
                {
                    return Ok(true);
                }
            }
            let usage = &payload["info"]["total_token_usage"];
            if let (Some(input), Some(output)) = (
                usage["input_tokens"].as_u64(),
                usage["output_tokens"].as_u64(),
            ) {
                latest = Some((input, output));
            }
            Ok(true)
        },
    )?;
    Ok(latest.map(
        |(input_tokens, output_tokens)| hackai_schema::SessionTokenUsage {
            session_digest: hex::encode(<Sha256 as Digest>::digest(
                format!("codex:{session}").as_bytes(),
            )),
            input_tokens,
            output_tokens,
        },
    ))
}

fn for_each_jsonl_record<R, F>(mut reader: R, mut visit: F) -> Result<(), ParseError>
where
    R: BufRead,
    F: FnMut(usize, &[u8], bool, bool) -> Result<bool, ParseError>,
{
    let mut line_number = 0_usize;
    let mut record_count = 0_usize;
    while let Some((line, overlong, terminated)) = read_bounded_jsonl_line(&mut reader)? {
        line_number = line_number.saturating_add(1);
        if !overlong && line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_FILE_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        if !visit(line_number, &line, overlong, terminated)? {
            break;
        }
    }
    Ok(())
}

fn read_bounded_jsonl_line<R: BufRead>(
    reader: &mut R,
) -> Result<Option<(Vec<u8>, bool, bool)>, io::Error> {
    let mut line = Vec::new();
    let mut overlong = false;
    let mut read_any = false;
    let mut terminated = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        read_any = true;
        let length =
            available
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(available.len(), |index| {
                    terminated = true;
                    index + 1
                });
        if !overlong {
            if line.len().saturating_add(length) <= MAX_JSONL_LINE_BYTES + 1 {
                line.extend_from_slice(&available[..length]);
            } else {
                line.clear();
                overlong = true;
            }
        }
        reader.consume(length);
        if terminated {
            break;
        }
    }
    if !read_any {
        return Ok(None);
    }
    if !overlong {
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            overlong = true;
            line.clear();
        }
    }
    Ok(Some((line, overlong, terminated)))
}

fn contains_working_directory<F>(value: &Value, matches: &mut F) -> bool
where
    F: FnMut(&str) -> bool,
{
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            (matches!(key.as_str(), "cwd" | "workdir" | "working_directory")
                && value.as_str().is_some_and(&mut *matches))
                || contains_working_directory(value, matches)
        }),
        Value::Array(values) => values
            .iter()
            .any(|value| contains_working_directory(value, matches)),
        _ => false,
    }
}

/// Codex CLI rollout adapter.  Rollouts include metadata, compaction, state,
/// and token-count records.  Only documented response/event message and tool
/// records become normalized events; unknown future records are ignored.
pub fn parse_codex_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let mut scan = CodexScan::default();
    let records = parse_codex_records(jsonl, project, rel_path, session, &mut scan)?;
    report_skipped(scan.skipped);
    Ok(settle_codex_prompts(records))
}

/// Context that Codex writes as a user message although nobody typed it.
fn is_injected_codex_message(content: &str) -> bool {
    let content = content.trim_start();
    [
        "# AGENTS.md instructions",
        "<codex_internal_context",
        "<environment_context",
        "<permissions",
        "<subagent_notification",
        "<turn_aborted",
        "<user_instructions",
        "<user_shell_command",
    ]
    .iter()
    .any(|prefix| content.starts_with(prefix))
}

/// Keep the record on the timeline, so block boundaries do not move, but stop
/// treating it as a human prompt.
fn relabel_codex_prompt<P, I>(event: &mut NormalizedEvent<P, I>, role: ActorRole) {
    event.kind = EventKind::Annotation;
    event.role = role;
    event.prompt = None;
}

/// Some Codex versions write each prompt twice, as a `response_item` and as an
/// `event_msg`. Count the second form only when it is the only one present.
fn settle_codex_prompts<P, I>(records: Vec<CodexRecord<P, I>>) -> Vec<NormalizedEvent<P, I>> {
    let is_prompt = |event: &NormalizedEvent<P, I>| event.kind == EventKind::PromptSubmitted;
    let has_primary = records
        .iter()
        .any(|(event, echo)| !echo && is_prompt(event));
    records
        .into_iter()
        .map(|(mut event, echo)| {
            if has_primary && echo && is_prompt(&event) {
                relabel_codex_prompt(&mut event, ActorRole::Harness);
            }
            event
        })
        .collect()
}

/// The flag marks an `event_msg` record.
type CodexRecord<P, I> = (NormalizedEvent<P, I>, bool);

/// State kept between calls when a file is streamed line by line.
#[derive(Default)]
struct CodexScan {
    /// Taken from the first session header.
    subagent: Option<bool>,
    skipped: usize,
}

fn parse_codex_records<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
    scan: &mut CodexScan,
) -> Result<Vec<CodexRecord<P, I>>, ParseError> {
    let mut parsed = Vec::new();
    let mut record_count = 0_usize;
    for (index, line) in jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_FILE_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            eprintln!(
                "Skipped oversized Codex transcript record at line {}",
                index + 1
            );
            continue;
        }
        let record: Value = match serde_json::from_str(line) {
            Ok(record) => record,
            // One damaged record must not hide the rest of the session.
            Err(_) => {
                scan.skipped += 1;
                continue;
            }
        };
        let Some(record_type) = record.get("type").and_then(Value::as_str) else {
            continue;
        };
        let Some(payload) = record.get("payload").or_else(|| record.get("item")) else {
            continue;
        };
        if record_type == "session_meta" && scan.subagent.is_none() {
            scan.subagent = Some(payload.pointer("/source/subagent").is_some());
        }
        let echo = record_type == "event_msg";
        let payload_type = value_type(payload);
        let message_role = codex_role(&record, record_type, payload_type);
        let tool_kind = codex_tool_kind(payload_type);
        if !is_codex_message_type(record_type, payload_type)
            && !(record_type == "response_item" && tool_kind.is_some())
        {
            continue;
        }
        let Some(time) = find_timestamp(&record) else {
            // A partially flushed rollout can contain a valid JSON object that
            // has not received its timestamp yet.  It is safe to revisit it.
            continue;
        };
        let id = hackai_schema::EventId(format!("codex-{session}-{index}"));
        if let Some(role) = message_role {
            let content = value_text(payload);
            let mut event = NormalizedEvent {
                schema_version: 1,
                id,
                occurred_at: UnixMillis(time),
                kind: if role == ActorRole::Human {
                    EventKind::PromptSubmitted
                } else {
                    EventKind::Annotation
                },
                role,
                source: EventSource::Codex,
                project: project.clone(),
                session: session.clone(),
                rel_path: rel_path.clone(),
                prompt: (role == ActorRole::Human).then_some(PromptFeatures {
                    char_len: content.chars().count().try_into().unwrap_or(u32::MAX),
                    has_attachment: false,
                    has_code_fence: content.contains("```"),
                    fullcaps: is_fullcaps_prompt(&content),
                    is_approval: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "yes" | "y" | "approve" | "approved"
                    ),
                    is_hypothesis: is_hypothesis_prompt(&content),
                    is_low_effort: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "continue" | "fix it" | "try again" | "go on"
                    ),
                }),
                tool: None,
                change: None,
                commit: None,
            };
            if role == ActorRole::Human {
                // A subagent's "user" is the agent that started it.
                if scan.subagent == Some(true) {
                    relabel_codex_prompt(&mut event, ActorRole::Agent);
                } else if is_injected_codex_message(&content) {
                    relabel_codex_prompt(&mut event, ActorRole::Harness);
                }
            }
            parsed.push((event, echo));
        } else if let Some(kind) = tool_kind {
            let name =
                find_named_string(payload, &["name", "tool_name", "command"]).unwrap_or_default();
            let output = value_text(payload);
            let class = classify_tool(name);
            let event = NormalizedEvent {
                schema_version: 1,
                id,
                occurred_at: UnixMillis(time),
                kind,
                role: ActorRole::Agent,
                source: EventSource::Codex,
                project: project.clone(),
                session: session.clone(),
                rel_path: rel_path.clone(),
                prompt: None,
                tool: Some(ToolFeatures {
                    class,
                    started_at: UnixMillis(time),
                    finished_at: (kind == EventKind::ToolFinished).then_some(UnixMillis(time)),
                    exit_code: find_exit_code(payload),
                    error_signature: (kind == EventKind::ToolFinished)
                        .then(|| signature_hash(&output))
                        .flatten(),
                    is_steering: matches!(class, ToolClass::Debug),
                    output_low_entropy: kind == EventKind::ToolFinished && low_entropy(&output),
                }),
                change: None,
                commit: None,
            };
            parsed.push((event, echo));
        }
    }
    Ok(parsed)
}

/// Gemini CLI session adapter.
pub fn parse_gemini_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let mut session_id = session.clone();
    let mut messages = std::collections::BTreeMap::<String, Value>::new();
    let mut record_count = 0_usize;

    for line in jsonl.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            continue;
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_FILE_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        // The role-based pass below reports damaged records.
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = record.get("sessionId").and_then(Value::as_str) {
            session_id = id.to_owned();
        }
        if let Some(id) = record.pointer("/$set/sessionId").and_then(Value::as_str) {
            session_id = id.to_owned();
        }
        if let Some(items) = record.get("messages").and_then(Value::as_array) {
            messages.clear();
            for message in items {
                insert_gemini_message(&mut messages, message);
            }
        }
        if let Some(items) = record.pointer("/$set/messages").and_then(Value::as_array) {
            messages.clear();
            for message in items {
                insert_gemini_message(&mut messages, message);
            }
        } else if let Some(message) = gemini_message(&record) {
            insert_gemini_message(&mut messages, message);
        }
        if let Some(patch) = record.get("$patch") {
            apply_gemini_patch(&mut messages, patch);
        }
        if let Some(rewind_to) = record.get("$rewindTo").and_then(Value::as_str)
            && let Some(rewind_time) = messages.get(rewind_to).and_then(find_timestamp)
        {
            messages.retain(|_, message| {
                find_timestamp(message).is_some_and(|time| time <= rewind_time)
            });
        }
    }

    // Older Gemini logs and compatible JSONL formats use `role` fields. Keep
    // those working while consuming current Gemini MessageRecord entries.
    let mut parsed = parse_harness_jsonl(
        jsonl,
        project.clone(),
        rel_path.clone(),
        session.clone(),
        EventSource::Gemini,
    )?;
    let mut current = messages
        .into_iter()
        .filter_map(|(id, message)| {
            let role = match message.get("type").and_then(Value::as_str)? {
                "user" => ActorRole::Human,
                "gemini" => ActorRole::Agent,
                _ => return None,
            };
            let time = find_timestamp(&message)?;
            let content = value_text(&message);
            let is_human = role == ActorRole::Human;
            Some(NormalizedEvent {
                schema_version: 1,
                id: hackai_schema::EventId(format!("Gemini-{session_id}-{id}")),
                occurred_at: UnixMillis(time),
                kind: if is_human {
                    EventKind::PromptSubmitted
                } else {
                    EventKind::Annotation
                },
                role,
                source: EventSource::Gemini,
                project: project.clone(),
                session: session_id.clone(),
                rel_path: rel_path.clone(),
                prompt: is_human.then_some(PromptFeatures {
                    char_len: content.chars().count().try_into().unwrap_or(u32::MAX),
                    has_attachment: false,
                    has_code_fence: content.contains("```"),
                    fullcaps: is_fullcaps_prompt(&content),
                    is_approval: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "yes" | "y" | "approve" | "approved"
                    ),
                    is_hypothesis: is_hypothesis_prompt(&content),
                    is_low_effort: matches!(
                        content.trim().to_ascii_lowercase().as_str(),
                        "continue" | "fix it" | "try again" | "go on"
                    ),
                }),
                tool: None,
                change: None,
                commit: None,
            })
        })
        .collect::<Vec<_>>();
    parsed.append(&mut current);
    parsed.sort_by_key(|event| event.occurred_at);
    Ok(parsed)
}

fn gemini_message(record: &Value) -> Option<&Value> {
    matches!(
        record.get("type").and_then(Value::as_str),
        Some("user" | "gemini")
    )
    .then_some(record)
}

fn insert_gemini_message(messages: &mut std::collections::BTreeMap<String, Value>, value: &Value) {
    if let Some(id) = value.get("id").and_then(Value::as_str)
        && gemini_message(value).is_some()
    {
        messages.insert(id.to_owned(), value.clone());
    }
}

fn apply_gemini_patch(messages: &mut std::collections::BTreeMap<String, Value>, patch: &Value) {
    if let Some(id) = patch.get("id").and_then(Value::as_str)
        && let Some(message) = messages.get_mut(id)
    {
        merge_gemini_message(message, patch);
    }
    if let Some(updates) = patch.get("updates").and_then(Value::as_array) {
        for update in updates {
            if let Some(id) = update.get("id").and_then(Value::as_str)
                && let Some(message) = messages.get_mut(id)
            {
                merge_gemini_message(message, update);
            }
        }
    }
    if let Some(remove_ids) = patch.get("removeIds").and_then(Value::as_array) {
        for id in remove_ids.iter().filter_map(Value::as_str) {
            messages.remove(id);
        }
    }
}

fn merge_gemini_message(message: &mut Value, patch: &Value) {
    if let (Some(target), Some(changes)) = (message.as_object_mut(), patch.as_object()) {
        for (key, value) in changes {
            if key != "id" {
                target.insert(key.clone(), value.clone());
            }
        }
    }
}

/// Sum Gemini CLI's per-message token summaries while the transcript is local.
/// Repeated message IDs keep their latest usage; only the session digest/counts
/// leave the device.
pub fn gemini_token_usage(
    jsonl: &str,
    fallback_session: &str,
    pauses: &[(i64, i64)],
) -> Vec<hackai_schema::SessionTokenUsage> {
    let mut session = fallback_session.to_owned();
    let mut per_message = std::collections::BTreeMap::<String, (u64, u64, i64)>::new();
    for line in jsonl.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = record.get("sessionId").and_then(Value::as_str) {
            session = id.to_owned();
        }
        if let Some(id) = record.pointer("/$set/sessionId").and_then(Value::as_str) {
            session = id.to_owned();
        }
        if let Some(items) = record.get("messages").and_then(Value::as_array) {
            per_message.clear();
            for message in items {
                collect_gemini_tokens(message, pauses, &mut per_message);
            }
        }
        if let Some(items) = record.pointer("/$set/messages").and_then(Value::as_array) {
            per_message.clear();
            for message in items {
                collect_gemini_tokens(message, pauses, &mut per_message);
            }
        } else if let Some(message) = gemini_message(&record) {
            collect_gemini_tokens(message, pauses, &mut per_message);
        }
        if let Some(patch) = record.get("$patch")
            && let Some(remove_ids) = patch.get("removeIds").and_then(Value::as_array)
        {
            for id in remove_ids.iter().filter_map(Value::as_str) {
                per_message.remove(id);
            }
        }
        if let Some(rewind_to) = record.get("$rewindTo").and_then(Value::as_str)
            && let Some((_, _, rewind_time)) = per_message.get(rewind_to).copied()
        {
            per_message.retain(|_, (_, _, time)| *time <= rewind_time);
        }
    }
    let (input_tokens, output_tokens) =
        per_message.values().fold((0_u64, 0_u64), |totals, usage| {
            (
                totals.0.saturating_add(usage.0),
                totals.1.saturating_add(usage.1),
            )
        });
    (input_tokens > 0 || output_tokens > 0)
        .then(|| hackai_schema::SessionTokenUsage {
            session_digest: hex::encode(Sha256::digest(format!("gemini:{session}").as_bytes())),
            input_tokens,
            output_tokens,
        })
        .into_iter()
        .collect()
}

fn collect_gemini_tokens(
    message: &Value,
    pauses: &[(i64, i64)],
    totals: &mut std::collections::BTreeMap<String, (u64, u64, i64)>,
) {
    if message.get("type").and_then(Value::as_str) != Some("gemini") {
        return;
    }
    let Some(id) = message.get("id").and_then(Value::as_str) else {
        return;
    };
    let Some(at) = find_timestamp(message) else {
        return;
    };
    if pauses.iter().any(|&(start, end)| start <= at && at < end) {
        return;
    }
    let tokens = &message["tokens"];
    if let (Some(input), Some(output)) = (tokens["input"].as_u64(), tokens["output"].as_u64())
        && (input != 0 || output != 0)
    {
        totals.insert(id.to_owned(), (input, output, at));
    }
}

/// OpenCode's older storage format is JSON/JSONL. Its record schema is close
/// enough to the common adapter that unknown records remain safely ignored.
pub fn parse_opencode_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl(jsonl, project, rel_path, session, EventSource::OpenCode)
}

/// Qwen Code CLI session adapter.
/// Expected JSONL format with role, content, timestamp fields.
pub fn parse_qwen_code_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl(jsonl, project, rel_path, session, EventSource::QwenCode)
}

/// Kimi Code CLI session adapter.
/// Expected JSONL format with role, content, timestamp fields.
pub fn parse_kimi_code_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl(jsonl, project, rel_path, session, EventSource::KimiCode)
}

/// Z.ai Code (Z Code) CLI session adapter.
/// Expected JSONL format with role, content, timestamp fields.
pub fn parse_z_code_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl(jsonl, project, rel_path, session, EventSource::ZCode)
}

/// GitHub Copilot CLI session adapter.
/// Expected JSONL format with role, content, timestamp fields.
pub fn parse_copilot_jsonl<P: Clone, I: Clone>(
    jsonl: &str,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_harness_jsonl(jsonl, project, rel_path, session, EventSource::Copilot)
}

/// Read the current OpenCode SQLite store without taking a write lock. Only
/// message metadata is used; malformed JSON rows are ignored rather than
/// aborting tracking while OpenCode is writing its database.
pub fn parse_opencode_sqlite<P: Clone, I: Clone>(
    database: &Path,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    parse_opencode_sqlite_scoped(database, None, project, rel_path, session)
}

/// Read only OpenCode messages belonging to a verified session directory.
/// Current OpenCode SQLite releases expose `session.directory` and
/// `message.session_id`; keeping this query scoped prevents a global database
/// from leaking another project into a tracked directory.
pub fn parse_opencode_sqlite_for_directory<P: Clone, I: Clone>(
    database: &Path,
    directory: &Path,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let directory = directory.to_string_lossy().into_owned();
    parse_opencode_sqlite_scoped(database, Some(&directory), project, rel_path, session)
}

/// Read OpenCode V1's stored assistant counters for exactly one project.
pub fn opencode_sqlite_token_usage(
    database: &Path,
    directory: &Path,
    pauses: &[(i64, i64)],
) -> Result<Vec<hackai_schema::SessionTokenUsage>, ParseError> {
    let db_error = |error: rusqlite::Error| ParseError::OpenCodeDatabase(error.to_string());
    let connection =
        rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(db_error)?;
    let (query, is_v2) = if sqlite_table_exists(&connection, "session_v2")?
        && sqlite_table_exists(&connection, "session_message")?
    {
        (
            "SELECT m.session_id, m.time_created, m.data, m.type FROM session_message m JOIN session_v2 s ON s.id = m.session_id WHERE s.directory = ?1 AND m.type = 'assistant' ORDER BY m.time_created, m.seq",
            true,
        )
    } else if sqlite_table_exists(&connection, "session")?
        && sqlite_table_exists(&connection, "message")?
    {
        (
            "SELECT m.session_id, m.time_created, m.data, NULL FROM message m JOIN session s ON s.id = m.session_id WHERE s.directory = ?1 ORDER BY m.time_created",
            false,
        )
    } else {
        return Err(ParseError::OpenCodeDatabase(
            "unsupported OpenCode database schema (expected v1 or v2 session tables)".into(),
        ));
    };
    let mut statement = connection.prepare(query).map_err(db_error)?;
    let rows = statement
        .query_map([directory.to_string_lossy().as_ref()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(db_error)?;
    let mut totals = std::collections::BTreeMap::<String, (u64, u64)>::new();
    for (index, row) in rows.enumerate() {
        if index >= MAX_JSONL_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        let (session, created, data, message_type) = row.map_err(db_error)?;
        if data.len() > MAX_JSONL_LINE_BYTES {
            return Err(ParseError::LineTooLong { line: index + 1 });
        }
        let Ok(record) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        if is_v2 && message_type.as_deref() != Some("assistant") {
            continue;
        }
        if !is_v2 && record["role"] != "assistant" {
            continue;
        }
        let start = if created.unsigned_abs() < 10_000_000_000 {
            created.saturating_mul(1_000)
        } else {
            created
        };
        if !pauses.is_empty()
            && record["time"]["completed"].as_i64().is_none_or(|end| {
                end < start
                    || pauses
                        .iter()
                        .any(|&(from, until)| from <= end && start < until)
            })
        {
            continue;
        }
        let usage = &record["tokens"];
        if let (Some(input), Some(output)) = (usage["input"].as_u64(), usage["output"].as_u64()) {
            let input = input
                .saturating_add(usage["cache"]["read"].as_u64().unwrap_or_default())
                .saturating_add(usage["cache"]["write"].as_u64().unwrap_or_default());
            if input != 0 || output != 0 {
                let counts = totals.entry(session).or_default();
                counts.0 = counts.0.saturating_add(input);
                counts.1 = counts.1.saturating_add(output);
            }
        }
    }
    Ok(totals
        .into_iter()
        .map(
            |(session, (input_tokens, output_tokens))| hackai_schema::SessionTokenUsage {
                session_digest: hex::encode(Sha256::digest(
                    format!("opencode:{session}").as_bytes(),
                )),
                input_tokens,
                output_tokens,
            },
        )
        .collect())
}

fn parse_opencode_sqlite_scoped<P: Clone, I: Clone>(
    database: &Path,
    directory: Option<&str>,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    let connection = rusqlite::Connection::open_with_flags(
        database,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|error| ParseError::OpenCodeDatabase(error.to_string()))?;
    let is_v2 = sqlite_table_exists(&connection, "session_v2")?
        && sqlite_table_exists(&connection, "session_message")?;
    let has_v1_session = sqlite_table_exists(&connection, "session")?;
    let is_v1 =
        sqlite_table_exists(&connection, "message")? && (has_v1_session || directory.is_none());
    if !is_v1 && !is_v2 {
        return Err(ParseError::OpenCodeDatabase(
            "unsupported OpenCode database schema (expected v1 or v2 session tables)".into(),
        ));
    }
    let query = match (is_v2, directory.is_some()) {
        (true, true) => {
            "SELECT m.time_created, m.data, m.session_id, m.type FROM session_message m JOIN session_v2 s ON s.id = m.session_id WHERE s.directory = ?1 ORDER BY m.time_created, m.seq"
        }
        (true, false) => {
            "SELECT time_created, data, session_id, type FROM session_message ORDER BY time_created, seq"
        }
        (false, true) => {
            "SELECT m.time_created, m.data, m.session_id, NULL FROM message m JOIN session s ON s.id = m.session_id WHERE s.directory = ?1 ORDER BY m.time_created"
        }
        (false, false) => {
            "SELECT time_created, data, NULL, NULL FROM message ORDER BY time_created"
        }
    };
    let mut statement = connection
        .prepare(query)
        .map_err(|error| ParseError::OpenCodeDatabase(error.to_string()))?;
    let rows = statement
        .query_map(rusqlite::params_from_iter(directory), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|error| ParseError::OpenCodeDatabase(error.to_string()))?;
    let mut jsonl = String::new();
    let mut sessions = Vec::new();
    let mut record_count = 0_usize;
    for (index, row) in rows.enumerate() {
        let (timestamp, data, event_session, message_type) =
            row.map_err(|error| ParseError::OpenCodeDatabase(error.to_string()))?;
        if data.len() > MAX_JSONL_LINE_BYTES {
            return Err(ParseError::LineTooLong { line: index + 1 });
        }
        let Ok(mut data) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        if is_v2 {
            let Some(object) = data.as_object_mut() else {
                continue;
            };
            let role = message_type.as_deref().unwrap_or_default();
            if !matches!(role, "user" | "assistant") {
                continue;
            }
            object.insert("role".into(), Value::String(role.to_owned()));
            object.insert("timestamp".into(), Value::Number(timestamp.into()));
            // OpenCode v2 stores user text as `text`; assistant content is an
            // array of typed blocks. The shared event normalizer only derives
            // local metadata from these fields and never uploads raw text.
            if role == "user"
                && object.get("content").is_none()
                && let Some(text) = object.get("text").cloned()
            {
                object.insert("content".into(), text);
            }
        }
        record_count += 1;
        if record_count > MAX_JSONL_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        let timestamp = if timestamp.unsigned_abs() < 10_000_000_000 {
            timestamp.saturating_mul(1_000)
        } else {
            timestamp
        };
        let record = serde_json::json!({"timestamp": timestamp, "payload": data}).to_string();
        if record.len() > MAX_JSONL_LINE_BYTES {
            return Err(ParseError::LineTooLong { line: index + 1 });
        }
        jsonl.push_str(&record);
        jsonl.push('\n');
        sessions.push(event_session);
    }
    parse_harness_jsonl_with_sessions(
        &jsonl,
        project,
        rel_path,
        session,
        EventSource::OpenCode,
        &sessions,
    )
}

fn sqlite_table_exists(connection: &rusqlite::Connection, table: &str) -> Result<bool, ParseError> {
    connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )
        .map_err(|error| ParseError::OpenCodeDatabase(error.to_string()))
}

/// Aider's markdown history marks prompts with `#### ` and records a time only
/// per chat. Prompts therefore share their chat's start time, one millisecond
/// apart to keep their order, and earn no time credit. `session_started_at`
/// covers prompts above the first chat header.
pub fn parse_aider_markdown<P: Clone, I: Clone>(
    markdown: &str,
    session_started_at: UnixMillis,
    project: I,
    rel_path: Option<P>,
    session: String,
) -> Vec<NormalizedEvent<P, I>> {
    let mut events = Vec::new();
    let mut started_at = session_started_at.0;
    let mut chat = session.clone();
    let mut lines = markdown.lines().enumerate().peekable();
    while let Some((index, line)) = lines.next() {
        if let Some(local_time) = line.strip_prefix("# aider chat started at ") {
            if let Some(time) = local_time_millis(local_time.trim()) {
                started_at = time;
                chat = format!("{session}-{time}");
            }
            continue;
        }
        let Some(first) = line.strip_prefix("####") else {
            continue;
        };
        let mut prompt = first.trim().to_owned();
        while let Some((_, next)) = lines.next_if(|(_, next)| next.starts_with("####")) {
            prompt.push('\n');
            prompt.push_str(next.trim_start_matches('#').trim());
        }
        let order = i64::try_from(events.len()).unwrap_or(i64::MAX);
        let normalized = prompt.trim().to_ascii_lowercase();
        events.push(NormalizedEvent {
            schema_version: 1,
            id: hackai_schema::EventId(format!("aider-{session}-{index}")),
            occurred_at: UnixMillis(started_at.saturating_add(order)),
            kind: EventKind::PromptSubmitted,
            role: ActorRole::Human,
            source: EventSource::Aider,
            project: project.clone(),
            session: chat.clone(),
            rel_path: rel_path.clone(),
            prompt: Some(PromptFeatures {
                char_len: prompt.chars().count().try_into().unwrap_or(u32::MAX),
                has_attachment: false,
                has_code_fence: prompt.contains("```"),
                fullcaps: is_fullcaps_prompt(&prompt),
                is_approval: matches!(normalized.as_str(), "yes" | "y" | "approve" | "approved"),
                is_hypothesis: is_hypothesis_prompt(&prompt),
                is_low_effort: matches!(
                    normalized.as_str(),
                    "continue" | "fix it" | "try again" | "go on"
                ),
            }),
            tool: None,
            change: None,
            commit: None,
        });
    }
    events
}

/// Aider writes local wall-clock time. SQLite already knows the local zone.
fn local_time_millis(value: &str) -> Option<i64> {
    rusqlite::Connection::open_in_memory()
        .ok()?
        .query_row(
            "SELECT CAST(strftime('%s', ?1, 'utc') AS INTEGER) * 1000",
            [value],
            |row| row.get::<_, Option<i64>>(0),
        )
        .ok()?
}

fn find_timestamp(record: &Value) -> Option<i64> {
    ["timestamp", "createdAt", "ts", "time_created", "created_at"]
        .iter()
        .find_map(|key| {
            record
                .get(key)
                .cloned()
                .and_then(|value| parse_timestamp(Some(value)))
        })
        .or_else(|| record.get("payload").and_then(find_timestamp))
}

/// Parse a full JSON thread exported by Amp. Only per-message timestamps are
/// used: the thread's creation time is not a safe estimate for message timing.
/// The full text is held only while deriving the normalized event features.
pub fn parse_amp_export<P: Clone, I: Clone>(
    json: &str,
    project: I,
    rel_path: Option<P>,
    fallback_session: String,
) -> Result<Vec<NormalizedEvent<P, I>>, ParseError> {
    if json.len() > MAX_JSONL_LINE_BYTES {
        return Err(ParseError::LineTooLong { line: 1 });
    }
    let thread: Value =
        serde_json::from_str(json).map_err(|source| ParseError::Json { line: 1, source })?;
    let session = thread
        .get("id")
        .or_else(|| thread.get("threadId"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or(&fallback_session)
        .to_owned();
    let Some(messages) = thread.get("messages").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if messages.len() > MAX_JSONL_RECORDS {
        return Err(ParseError::TooManyRecords);
    }
    let mut records = String::new();
    for message in messages {
        let Some(role) = message.get("role").and_then(Value::as_str) else {
            continue;
        };
        if !matches!(role, "user" | "assistant" | "agent" | "human") {
            continue;
        }
        let timestamp = ["timestamp", "createdAt", "created_at"]
            .iter()
            .find_map(|key| {
                message
                    .get(key)
                    .and_then(|value| parse_timestamp(Some(value.clone())))
            });
        let Some(timestamp) = timestamp else {
            continue;
        };
        let content = if matches!(role, "user" | "human") {
            amp_user_text(message.get("content"))
        } else {
            String::new()
        };
        let record = serde_json::json!({
            "role": role,
            "timestamp": timestamp,
            "content": content,
        });
        records.push_str(
            &serde_json::to_string(&record)
                .map_err(|source| ParseError::Json { line: 1, source })?,
        );
        records.push('\n');
    }
    parse_harness_jsonl(&records, project, rel_path, session, EventSource::Amp)
}

fn amp_user_text(content: Option<&Value>) -> String {
    let mut text = Vec::new();
    match content {
        Some(Value::String(value)) => text.push(value.as_str()),
        Some(Value::Array(blocks)) => {
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(value) = block.get("text").and_then(Value::as_str)
                {
                    text.push(value);
                }
            }
        }
        Some(Value::Object(block)) if block.get("type").and_then(Value::as_str) == Some("text") => {
            if let Some(value) = block.get("text").and_then(Value::as_str) {
                text.push(value);
            }
        }
        _ => {}
    }
    text.join("\n")
}

fn find_role(record: &Value) -> Option<&str> {
    record
        .get("role")
        .and_then(Value::as_str)
        .or_else(|| {
            record
                .get("message")
                .and_then(|value| value.get("role"))
                .and_then(Value::as_str)
        })
        .or_else(|| record.get("payload").and_then(find_role))
}

fn value_text(value: &Value) -> String {
    fn visit(value: &Value, output: &mut Vec<String>) {
        match value {
            Value::Object(map) => {
                for key in ["text", "content", "input", "output"] {
                    if let Some(value) = map.get(key) {
                        visit(value, output);
                    }
                }
            }
            Value::Array(values) => values.iter().for_each(|value| visit(value, output)),
            Value::String(value) => output.push(value.clone()),
            _ => {}
        }
    }
    let mut output = Vec::new();
    visit(value, &mut output);
    output.join("\n")
}

/// Visit human Claude Code prompts while their transcript text is in memory.
/// The callback must derive and retain only the data it needs; this crate does
/// not serialize or return prompt text.
pub fn visit_claude_prompts(
    jsonl: &str,
    mut visitor: impl FnMut(UnixMillis, &str),
) -> Result<(), ParseError> {
    let mut record_count = 0_usize;
    for (index, line) in jsonl.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.len() > MAX_JSONL_LINE_BYTES {
            return Err(ParseError::LineTooLong { line: index + 1 });
        }
        record_count = record_count.saturating_add(1);
        if record_count > MAX_JSONL_RECORDS {
            return Err(ParseError::TooManyRecords);
        }
        let record: ClaudeLine = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(_) if index + 1 == jsonl.lines().count() && !jsonl.ends_with('\n') => continue,
            Err(source) => {
                return Err(ParseError::Json {
                    line: index + 1,
                    source,
                });
            }
        };
        if role(&record) != Some("assistant") {
            let time =
                parse_timestamp(record.timestamp).ok_or(ParseError::MissingTime(index + 1))?;
            visitor(
                UnixMillis(time),
                &content_text(
                    record
                        .message
                        .as_ref()
                        .and_then(|message| message.content.as_ref()),
                ),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemini_current_jsonl_messages_and_token_usage_are_imported() {
        let transcript = r#"
{"sessionId":"gemini-session","projectHash":"project-hash","startTime":"2026-12-02T00:00:00.000Z"}
{"id":"user-1","type":"user","timestamp":"2026-12-02T00:00:00.000Z","content":[{"text":"Fix the sync bug"}]}
{"id":"assistant-1","type":"gemini","timestamp":"2026-12-02T00:00:01.000Z","content":[{"text":"Checking the request"}],"tokens":{"input":100,"output":20,"cached":10,"total":120}}
{"id":"assistant-1","type":"gemini","timestamp":"2026-12-02T00:00:01.500Z","content":[{"text":"Checking the request"}],"tokens":{"input":120,"output":25,"cached":10,"total":145}}
{"id":"assistant-2","type":"gemini","timestamp":"2026-12-02T00:00:02.000Z","content":[{"text":"Fixed"}],"tokens":{"input":7,"output":3,"total":10}}
"#;
        let events = parse_gemini_jsonl(transcript, "project", None::<String>, "fallback".into())
            .unwrap_or_default();
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].role, ActorRole::Human);
        assert_eq!(
            events[0].prompt.as_ref().map(|prompt| prompt.char_len),
            Some(16)
        );
        assert_eq!(events[1].role, ActorRole::Agent);
        assert_eq!(events[1].session, "gemini-session");

        let usage = gemini_token_usage(transcript, "fallback", &[]);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].session_digest.len(), 64);
        assert_eq!((usage[0].input_tokens, usage[0].output_tokens), (127, 28));

        let pause_start = parse_timestamp(Some(serde_json::json!("2026-12-02T00:00:01.750Z")))
            .unwrap_or_default();
        let pause_end = parse_timestamp(Some(serde_json::json!("2026-12-02T00:00:02.500Z")))
            .unwrap_or_default();
        let paused_usage = gemini_token_usage(transcript, "fallback", &[(pause_start, pause_end)]);
        assert_eq!(
            (paused_usage[0].input_tokens, paused_usage[0].output_tokens),
            (120, 25)
        );
    }

    #[test]
    fn claude_usage_counts_all_input_sources_and_deduplicates_messages() {
        let transcript = r#"
{"type":"assistant","sessionId":"test","timestamp":100,"message":{"role":"assistant","id":"first","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":2}}}
{"type":"assistant","sessionId":"test","timestamp":200,"message":{"role":"assistant","id":"first","usage":{"input_tokens":10,"cache_creation_input_tokens":20,"cache_read_input_tokens":30,"output_tokens":5}}}
{"type":"assistant","sessionId":"test","timestamp":300,"message":{"role":"assistant","id":"second","usage":{"input_tokens":7,"output_tokens":3}}}
"#;
        assert_eq!(
            claude_token_usage(transcript, "fallback", &[])
                .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((67, 8))
        );
        assert_eq!(
            claude_token_usage(transcript, "fallback", &[(150, 250)])
                .map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((7, 3))
        );
    }

    #[test]
    fn drops_prompt_text() {
        let events = parse_claude_jsonl(
            "{\"timestamp\":1,\"role\":\"user\",\"message\":{\"content\":\"secret\"}}",
            (),
            None::<()>,
            "s".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(events[0].prompt.as_ref().map(|p| p.char_len), Some(6));
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("secret"));
    }
    #[test]
    fn parses_claude_envelope_roles_content_blocks_and_rfc3339_time() {
        let events = parse_claude_jsonl(
            r#"{"timestamp":"2025-01-01T00:00:00.123Z","message":{"role":"user","content":[{"type":"text","text":"PRIVATE_PROMPT"}]}}
{"timestamp":"2025-01-01T00:00:01+00:00","message":{"role":"assistant","content":[{"type":"text","text":"ran cargo test"}]}}"#,
            (),
            None::<()>,
            "s".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].occurred_at, UnixMillis(1_735_689_600_123));
        assert_eq!(events[0].role, ActorRole::Human);
        assert_eq!(events[1].role, ActorRole::Agent);
        assert_eq!(events[1].kind, EventKind::Annotation);
        assert!(events[1].tool.is_none());
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_PROMPT"));
    }
    #[test]
    fn claude_extracts_tool_blocks_without_treating_results_as_prompts() {
        let events = parse_claude_jsonl(
            r#"{"type":"assistant","timestamp":1,"message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash"}]}}
{"type":"user","timestamp":2,"message":{"role":"user","content":[{"type":"tool_result","content":"error: PRIVATE_PATH /tmp/private"}]}}
{"type":"summary","timestamp":3,"message":{"role":"user","content":"PRIVATE_SUMMARY"}}"#,
            (),
            None::<()>,
            "s".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, EventKind::ToolStarted);
        assert_eq!(events[1].kind, EventKind::ToolFinished);
        assert_eq!(events[1].role, ActorRole::Agent);
        assert!(
            events[1]
                .tool
                .as_ref()
                .and_then(|tool| tool.error_signature.as_ref())
                .is_some()
        );
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_PATH"));
        assert!(!encoded.contains("PRIVATE_SUMMARY"));
    }
    #[test]
    fn codex_ignores_metadata_and_extracts_tool_records() {
        let events = parse_codex_jsonl(
            r#"{"type":"session_meta","timestamp":1,"payload":{"role":"user","content":"PRIVATE_META"}}
{"type":"response_item","timestamp":2,"payload":{"type":"message","role":"user","content":"PRIVATE_USER"}}
{"type":"response_item","timestamp":3,"payload":{"type":"function_call","name":"cargo test"}}
{"type":"response_item","timestamp":4,"payload":{"type":"function_call_output","exit_code":1,"output":"error: PRIVATE_OUTPUT"}}
{"type":"compacted","timestamp":5,"payload":{"role":"user","content":"PRIVATE_COMPACT"}}"#,
            (),
            None::<()>,
            "codex".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].kind, EventKind::PromptSubmitted);
        assert_eq!(events[1].kind, EventKind::ToolStarted);
        assert_eq!(
            events[1].tool.as_ref().map(|tool| tool.class),
            Some(ToolClass::Test)
        );
        assert_eq!(events[2].kind, EventKind::ToolFinished);
        assert_eq!(
            events[2].tool.as_ref().and_then(|tool| tool.exit_code),
            Some(1)
        );
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_"));
    }

    #[test]
    fn streams_codex_rollouts_and_preserves_source_line_ids()
    -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "hackai-parser-codex-stream-{}.jsonl",
            std::process::id()
        ));
        let transcript = concat!(
            "{\"type\":\"turn_context\",\"payload\":{\"cwd\":\"/work/project\"}}\n",
            "{\"type\":\"response_item\",\"timestamp\":2,\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":\"PRIVATE_PROMPT\"}}\n",
            "{\"type\":\"event_msg\",\"timestamp\":3,\"payload\":{\"type\":\"token_count\",\"info\":{\"total_token_usage\":{\"input_tokens\":17,\"output_tokens\":4}}}}"
        );
        std::fs::write(&path, transcript)?;
        let events = parse_codex_jsonl_file(&path, "project", None::<String>, "stream".into())?;
        let matches =
            codex_jsonl_file_matches_directory(&path, |candidate| candidate == "/work/project")?;
        let usage = codex_token_usage_file(&path, "stream", &[])?;
        std::fs::remove_file(&path)?;

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id.0, "codex-stream-1");
        assert!(matches);
        assert_eq!(
            usage.map(|usage| (usage.input_tokens, usage.output_tokens)),
            Some((17, 4))
        );
        let encoded = serde_json::to_string(&events)?;
        assert!(!encoded.contains("PRIVATE_PROMPT"));
        Ok(())
    }
    #[test]
    fn ignores_a_partial_final_jsonl_record() {
        let events = parse_claude_jsonl(
            "{\"timestamp\":1,\"role\":\"user\",\"message\":{\"content\":\"ok\"}}\n{\"timestamp\":2",
            (),
            None::<()>,
            "s".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(events.len(), 1);
    }
    #[test]
    fn parses_codex_and_gemini_message_envelopes_without_text_serialization() {
        let codex = parse_codex_jsonl(
            r#"{"timestamp":"2025-01-01T00:00:00Z","type":"response_item","payload":{"role":"user","content":[{"type":"input_text","text":"PRIVATE_CODEX"}]}}
{"timestamp":"2025-01-01T00:00:01Z","type":"response_item","payload":{"role":"assistant","content":[{"type":"output_text","text":"cargo test"}]}}"#,
            (),
            None::<()>,
            "codex".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        let gemini = parse_gemini_jsonl(
            r#"{"timestamp":1000,"message":{"role":"user","content":"PRIVATE_GEMINI"}}"#,
            (),
            None::<()>,
            "gemini".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(codex.len(), 2);
        assert_eq!(codex[0].source, EventSource::Codex);
        assert_eq!(gemini[0].source, EventSource::Gemini);
        let encoded = serde_json::to_string(&(codex, gemini)).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_CODEX"));
        assert!(!encoded.contains("PRIVATE_GEMINI"));
    }
    #[test]
    fn parses_aider_prompts_without_inventing_time() {
        let events = parse_aider_markdown(
            "#### early\n# aider chat started at 2026-01-02 03:04:05\n> Tokens: 5 sent\n#### PRIVATE_AIDER\n#### second line\nassistant reply\n#### fix it",
            UnixMillis(5_000),
            (),
            None::<()>,
            "aider".into(),
        );
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].occurred_at, UnixMillis(5_000));
        assert_ne!(events[0].session, events[1].session);
        assert_eq!(events[2].occurred_at.0 - events[1].occurred_at.0, 1);
        // Any real zone is within 14 hours of UTC.
        assert!((events[1].occurred_at.0 - 1_767_323_045_000).abs() <= 14 * 3_600_000);
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_AIDER"));
    }

    #[test]
    fn codex_counts_only_prompts_a_person_typed() -> Result<(), Box<dyn std::error::Error>> {
        let message = |time: i64, text: &str| {
            serde_json::json!({"timestamp":time,"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":text}]}}).to_string()
        };
        let echo = |time: i64, text: &str| {
            serde_json::json!({"timestamp":time,"type":"event_msg","payload":{"type":"user_message","message":text}}).to_string()
        };
        let meta = |source: Value| {
            serde_json::json!({"timestamp":1,"type":"session_meta","payload":{"id":"x","source":source}}).to_string()
        };
        let body = [
            message(2, "<environment_context>cwd</environment_context>"),
            message(3, "fix the parser"),
            echo(3, "fix the parser"),
            "{damaged".to_owned(),
            message(4, "<image name=[Image #1]>look"),
        ]
        .join("\n");
        let path = std::env::temp_dir().join(format!("hackai-codex-{}.jsonl", std::process::id()));
        for (header, body, prompts, total) in [
            (meta("cli".into()), body.clone(), 2, 4),
            (meta(serde_json::json!({"subagent":"review"})), body, 0, 4),
            (meta("cli".into()), echo(3, "only form"), 1, 1),
        ] {
            let input = format!("{header}\n{body}\n");
            std::fs::write(&path, &input)?;
            for events in [
                parse_codex_jsonl(&input, (), None::<()>, "s".into())?,
                parse_codex_jsonl_file(&path, (), None::<()>, "s".into())?,
            ] {
                let human = events.iter().filter(|event| event.role == ActorRole::Human);
                assert_eq!((human.count(), events.len()), (prompts, total));
            }
        }
        std::fs::remove_file(path)?;
        Ok(())
    }
    #[test]
    fn opencode_tokens_stay_project_scoped_and_exclude_pauses()
    -> Result<(), Box<dyn std::error::Error>> {
        let path =
            std::env::temp_dir().join(format!("hackai-parser-usage-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = rusqlite::Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE session(id TEXT, directory TEXT);
            CREATE TABLE message(session_id TEXT, time_created INTEGER, data TEXT);
            INSERT INTO session VALUES ('demo', '/work'), ('next', '/work'), ('other', '/outside');",
        )?;
        let now = 1_735_689_600_000_i64;
        for (session, start) in [("demo", now), ("demo", now + 200), ("other", now)] {
            let data = serde_json::json!({"role":"assistant","time":{"completed":start+100},
                "tokens":{"input":20,"output":3,"cache":{"read":10,"write":5}}});
            db.execute(
                "INSERT INTO message VALUES (?1, ?2, ?3)",
                rusqlite::params![session, start, data.to_string()],
            )?;
        }
        db.execute(
            "INSERT INTO message VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "next",
                now + 150,
                r#"{"role":"user","content":"synthetic"}"#
            ],
        )?;
        drop(db);
        let usage =
            opencode_sqlite_token_usage(&path, Path::new("/work"), &[(now + 250, now + 350)])?;
        let events = parse_opencode_sqlite_for_directory(
            &path,
            Path::new("/work"),
            (),
            None::<()>,
            "legacy".into(),
        )?;
        assert_eq!(
            events
                .iter()
                .map(|event| event.session.as_str())
                .collect::<Vec<_>>(),
            vec!["demo", "next", "demo"]
        );
        assert_eq!(events[1].id.0, "OpenCode-legacy-1");
        std::fs::remove_file(path)?;
        assert_eq!(usage.len(), 1);
        assert_eq!((usage[0].input_tokens, usage[0].output_tokens), (35, 3));
        Ok(())
    }

    #[test]
    fn reads_opencode_v2_sqlite_schema_and_tokens() -> Result<(), Box<dyn std::error::Error>> {
        let path = std::env::temp_dir().join(format!(
            "hackai-parser-opencode-v2-{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let db = rusqlite::Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, directory TEXT);
             CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, data TEXT);
             INSERT INTO session_v2 VALUES ('demo', '/work'), ('other', '/outside');",
        )?;
        let user = serde_json::json!({"text":"PRIVATE_V2_PROMPT"});
        let assistant = serde_json::json!({
            "time":{"completed":1_735_689_600_100_i64},
            "content":[{"type":"text","text":"PRIVATE_V2_REPLY"}],
            "tokens":{"input":20,"output":3,"cache":{"read":10,"write":5}}
        });
        db.execute(
            "INSERT INTO session_message VALUES ('u', 'demo', 'user', 1, ?1, ?2)",
            rusqlite::params![1_735_689_600_000_i64, user.to_string()],
        )?;
        db.execute(
            "INSERT INTO session_message VALUES ('a', 'demo', 'assistant', 2, ?1, ?2)",
            rusqlite::params![1_735_689_600_050_i64, assistant.to_string()],
        )?;
        db.execute(
            "INSERT INTO session_message VALUES ('x', 'other', 'assistant', 1, ?1, ?2)",
            rusqlite::params![1_735_689_600_000_i64, assistant.to_string()],
        )?;
        drop(db);

        let usage = opencode_sqlite_token_usage(&path, Path::new("/work"), &[])?;
        let events = parse_opencode_sqlite_for_directory(
            &path,
            Path::new("/work"),
            (),
            None::<()>,
            "v2".into(),
        )?;
        let _ = std::fs::remove_file(path);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].kind, EventKind::PromptSubmitted);
        assert_eq!(events[1].kind, EventKind::ToolFinished);
        assert_eq!(usage.len(), 1);
        assert_eq!((usage[0].input_tokens, usage[0].output_tokens), (35, 3));
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_V2_"));
        Ok(())
    }

    #[test]
    fn reads_opencode_sqlite_read_only() {
        let path = std::env::temp_dir().join(format!("hackai-parser-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let connection = rusqlite::Connection::open(&path).unwrap_or_else(|_| unreachable!());
            connection
                .execute("CREATE TABLE message (time_created INTEGER, data TEXT)", [])
                .unwrap_or_else(|_| unreachable!());
            connection
                .execute(
                    "INSERT INTO message (time_created, data) VALUES (?1, ?2)",
                    rusqlite::params![
                        1_735_689_600_i64,
                        r#"{"role":"user","content":"PRIVATE_OPENCODE"}"#
                    ],
                )
                .unwrap_or_else(|_| unreachable!());
        }
        let events = parse_opencode_sqlite(&path, (), None::<()>, "opencode".into())
            .unwrap_or_else(|_| unreachable!());
        let _ = std::fs::remove_file(&path);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].source, EventSource::OpenCode);
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("PRIVATE_OPENCODE"));
    }
    #[test]
    fn rejects_oversized_opencode_sqlite_row() {
        let path =
            std::env::temp_dir().join(format!("hackai-parser-oversized-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let connection = rusqlite::Connection::open(&path).unwrap_or_else(|_| unreachable!());
            connection
                .execute("CREATE TABLE message (time_created INTEGER, data TEXT)", [])
                .unwrap_or_else(|_| unreachable!());
            connection
                .execute(
                    "INSERT INTO message (time_created, data) VALUES (1, ?1)",
                    [serde_json::json!({"role":"user","content":"x".repeat(MAX_JSONL_LINE_BYTES)}).to_string()],
                )
                .unwrap_or_else(|_| unreachable!());
        }
        let result = parse_opencode_sqlite(&path, (), None::<()>, "opencode".into());
        let _ = std::fs::remove_file(&path);
        assert!(matches!(result, Err(ParseError::LineTooLong { line: 1 })));
    }
    #[test]
    fn claude_keeps_the_rest_of_a_session_after_bad_records() {
        let good = r#"{"timestamp":1,"role":"user","message":{"content":"hi"}}"#;
        let input = format!(
            "{good}\n{}\n{{\"role\":\"user\"}}\n{good}\n",
            "x".repeat(MAX_JSONL_LINE_BYTES + 1)
        );
        let events = parse_claude_jsonl(&input, (), None::<()>, "s".into()).unwrap_or_default();
        assert_eq!(events.len(), 2);
        let long = format!("{good}\n").repeat(MAX_JSONL_RECORDS + 1);
        let events = parse_claude_jsonl(&long, (), None::<()>, "s".into()).unwrap_or_default();
        assert_eq!(events.len(), MAX_JSONL_RECORDS + 1);
    }

    #[test]
    fn classifies_claude_write_tools_as_file_writes() {
        assert_eq!(classify_tool("Write"), ToolClass::FileWrite);
        assert_eq!(classify_tool("Edit"), ToolClass::FileWrite);
        assert_eq!(classify_tool("MultiEdit"), ToolClass::FileWrite);
        assert_eq!(classify_tool("NotebookEdit"), ToolClass::FileWrite);
    }

    #[test]
    fn classifies_bash_as_shell() {
        assert_eq!(classify_tool("Bash"), ToolClass::Shell);
        assert_eq!(classify_tool("sh"), ToolClass::Shell);
    }

    #[test]
    fn recognizes_agent_git_commit_without_storing_command() {
        let events = parse_claude_jsonl(
            r#"{"type":"assistant","timestamp":1,"message":{"role":"assistant","content":[{"type":"tool_use","name":"Bash","input":{"command":"git commit -m PRIVATE_MSG"}}]}}"#,
            (),
            None::<()>,
            "s".into(),
        )
        .unwrap_or_else(|_| unreachable!());
        let commit = events
            .iter()
            .find(|event| event.kind == EventKind::GitCommit)
            .unwrap_or_else(|| unreachable!());
        assert_eq!(commit.role, ActorRole::Agent);
        assert!(commit.commit.is_none(), "no SHA may be stored");
        let encoded = serde_json::to_string(&events).unwrap_or_else(|_| unreachable!());
        assert!(!encoded.contains("git commit"));
        assert!(!encoded.contains("PRIVATE_MSG"));
        assert!(!encoded.contains("sha"));
    }
}

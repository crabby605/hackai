//! Deterministic, derived-only local dialogue processor.
//!
//! This module deliberately operates on the normalized event store rather
//! than transcript files.  It therefore cannot accidentally place prompt or
//! tool text in its output.  Where the stored evidence is insufficient, it
//! emits no label instead of guessing.

use crate::state;
use hackai_schema::{
    ActorRole, AgentState, DialogueTurn, EventId, EventKind, EventSource, FailureContext,
    InformationBucket, NormalizedEvent, ToolClass, UserAct, VerificationState,
};
use hackai_scorer::{
    FormulaConfig, PesdoFactors, TimeAccountingConfig, account_time, process_delta, score_pesdo,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

const PROCESSOR_VERSION: &str = "dialogue-processor-v1";

#[derive(Debug, Serialize, serde::Deserialize)]
pub struct ProcessorOutput {
    pub processor_version: &'static str,
    pub formula_version: u16,
    pub generated_at_unix_ms: i64,
    pub event_count: usize,
    pub dialogue_turns: Vec<DialogueTurn>,
    pub episodes: Vec<EpisodeSummary>,
}

#[derive(Debug, Serialize, serde::Deserialize)]
pub struct EpisodeSummary {
    pub session_group: String,
    pub episode_id: String,
    pub started_at_unix_ms: i64,
    pub ended_at_unix_ms: i64,
    pub event_count: usize,
    pub dialogue_turn_count: usize,
    pub attempts: u32,
    pub agent_name: String,
    #[serde(default)]
    pub session_titles: Vec<String>,
    pub process_delta: i32,
    /// Deterministic 0–1000 PESDO score. It contains only derived features;
    /// raw prompts, replies, paths and tool output never leave the machine.
    pub pesdo_score_permille: u16,
    pub outcome: Outcome,
    pub resolved: bool,
    pub human_active_millis: u64,
    #[serde(default)]
    pub response_to_prompt_millis: u64,
    #[serde(default)]
    pub activity_seconds: std::collections::BTreeMap<String, u64>,
    pub attended_agent_millis: u64,
    pub union_millis: u64,
    #[serde(default)]
    pub credited_millis: u64,
    /// Event times and types the server recalculates the hours from.
    #[serde(default, skip_serializing)]
    pub credit_timeline: Vec<hackai_scorer::CreditEvent>,
}

/// Outcome deliberately remains separate from process.  A commit alone is
/// not proof that work shipped, so it remains `Unverified` absent a green
/// verification event in the episode.
#[derive(Clone, Copy, Debug, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Shipped,
    EndedRed,
    Unverified,
}

pub fn user_turn_sentence(turn: &DialogueTurn) -> String {
    let action = match turn.user_act {
        UserAct::Specify => "You gave the agent a concrete task or constraint",
        UserAct::ReportFailure => "You reported a failure",
        UserAct::Steer => "You redirected the work",
        UserAct::Decide => "You made a decision or answered a question",
        UserAct::Approve => "You approved the direction or result",
        UserAct::RejectOrRevert => "You rejected or reverted a result",
        UserAct::Interrupt => "You interrupted the current work",
        UserAct::AskToUnderstand => "You asked for an explanation",
        UserAct::Nudge => "You asked the agent to continue",
        UserAct::Meta => "You gave process guidance",
    };
    let information = match turn.new_information {
        InformationBucket::None => "little new context",
        InformationBucket::Low => "some new context",
        InformationBucket::Medium => "useful context",
        InformationBucket::High => "substantial context",
    };
    let size = match turn.prompt_length_bucket {
        0 => "unavailable",
        1 => "very short",
        2 => "short",
        3 => "detailed",
        _ => "long",
    };
    format!(
        "{action}. The prompt contained {information} and was {size} (classifier confidence {}%).",
        turn.act_confidence_permille / 10
    )
}

pub fn agent_turn_sentence(turn: &DialogueTurn) -> String {
    let result = match turn.verification {
        VerificationState::Green => "The agent's result passed a recorded check",
        VerificationState::Red => "The agent's result failed a recorded check",
        VerificationState::Unverified => "The agent's changes have not been verified",
        VerificationState::NotApplicable => match turn.agent_state {
            AgentState::AwaitingResponse => "No agent response has been recorded yet",
            AgentState::Planned => "The agent planned the next step",
            AgentState::Explained => "The agent explained the current result",
            AgentState::Asked => "The agent asked for more input",
            AgentState::Looping => "The agent repeated an unsuccessful path",
            AgentState::ToolError => "The agent encountered a tool error",
            AgentState::Blocked => "The agent could not continue",
            _ => "The trace did not record a verification check",
        },
    };
    format!(
        "{result}; the trace recorded {} write actions and {} tool errors.",
        turn.files_changed_bucket, turn.tool_errors
    )
}

pub fn latency_sentence(bucket: u8) -> &'static str {
    match bucket {
        0 => "The next prompt followed within about 5 seconds.",
        1 => "The next prompt followed within about 5 to 30 seconds.",
        2 => "The next prompt followed within about 30 seconds to 2 minutes.",
        3 => "The next prompt followed within about 2 to 10 minutes.",
        4 => "The next prompt followed after more than 10 minutes.",
        _ => "There was no prior agent response to measure.",
    }
}

pub fn process(root: &Path) -> io::Result<ProcessorOutput> {
    let events = read_events(root)?;
    let config = load_formula(root)?;
    let mut turns = Vec::new();
    let mut episodes = Vec::new();
    // Keep concurrent harness sessions separate. Grouping the entire project
    // timeline together makes one harness inherit another harness's activity
    // and hides the real session boundaries from dashboards and review.
    let pauses = state::pause_windows(root)?;
    let mut timeline = events;
    timeline.retain(|event| !state::within_pause(&pauses, event.occurred_at.0));
    timeline.sort_by_key(|event| (event.occurred_at.0, event.id.0.clone()));
    let generated_at_unix_ms = timeline
        .iter()
        .map(|event| event.occurred_at.0)
        .max()
        .unwrap_or(read_latest_timestamp(root)?);
    let mut session_groups =
        std::collections::BTreeMap::<(String, String), Vec<NormalizedEvent<String, String>>>::new();
    for event in timeline {
        session_groups
            .entry((format!("{:?}", event.source), event.session.clone()))
            .or_default()
            .push(event);
    }
    for ((source_name, session_name), timeline) in &mut session_groups {
        let mut start = 0_usize;
        for index in 1..=timeline.len() {
            let previous = timeline[index - 1].occurred_at.0;
            let next = timeline.get(index).map(|event| event.occurred_at.0);
            let gap = next.map_or(0, |timestamp| timestamp.saturating_sub(previous));
            let crossed_pause = next.is_some_and(|timestamp| {
                pauses
                    .iter()
                    .any(|&(start, end)| start < end && previous < end && start <= timestamp)
            });
            let boundary = next.is_none() || gap > config.episode_gap_millis || crossed_pause;
            if boundary {
                let episode_events = &timeline[start..index];
                let session_identity = format!("{source_name}:{session_name}");
                let episode_id = episode_id(
                    &session_identity,
                    episode_events.first().map_or(0, |e| e.occurred_at.0),
                );
                let started_at_unix_ms = episode_events
                    .first()
                    .map_or(0, |event| event.occurred_at.0);
                let ended_at_unix_ms = episode_events
                    .last()
                    .map_or(started_at_unix_ms, |event| event.occurred_at.0);
                let episode_turns = label_episode(episode_events, &episode_id, config.version);
                let accounting = account_time(episode_events, TimeAccountingConfig::default());
                let process_delta = process_delta(
                    &episode_turns
                        .iter()
                        .map(|turn| (turn.agent_state, turn.user_act, turn.context))
                        .collect::<Vec<_>>(),
                    &config.transition_rules,
                    config.pesdo.process_delta_limit,
                );
                let outcome = outcome(episode_events);
                let pesdo_score_permille = episode_pesdo_score(
                    episode_events,
                    &episode_turns,
                    &accounting,
                    process_delta,
                    &config,
                );
                episodes.push(EpisodeSummary {
                    // Hook and imported copies of a session share a group, which
                    // lets the server replace the copy it already stored.
                    session_group: episode_id_for_group(&format!(
                        "{source_name}:{}",
                        imported_session_id(episode_events[0].source, session_name)
                    )),
                    episode_id,
                    started_at_unix_ms,
                    ended_at_unix_ms,
                    event_count: episode_events.len(),
                    dialogue_turn_count: episode_turns.len(),
                    attempts: u32::try_from(episode_turns.len()).unwrap_or(u32::MAX),
                    agent_name: agent_name(episode_events).to_owned(),
                    session_titles: if state::feedback_enabled(root) {
                        episode_events
                            .iter()
                            .map(|event| &event.session)
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .filter_map(|session| state::session_title(root, session))
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .take(12)
                            .collect()
                    } else {
                        Vec::new()
                    },
                    process_delta,
                    pesdo_score_permille,
                    resolved: matches!(outcome, Outcome::Shipped),
                    outcome,
                    human_active_millis: accounting.human_active_millis,
                    response_to_prompt_millis: accounting.response_to_prompt_millis,
                    activity_seconds: Default::default(),
                    attended_agent_millis: accounting.agent_attended_millis,
                    union_millis: accounting.union_millis,
                    credited_millis: accounting.credited_millis,
                    credit_timeline: hackai_scorer::credit_timeline(episode_events),
                });
                turns.extend(episode_turns);
                start = index;
            }
        }
    }
    episodes.sort_by_key(|episode| (episode.started_at_unix_ms, episode.episode_id.clone()));

    attach_activity(&mut episodes, &crate::activity::completed(root)?, &pauses);

    // The timestamp comes directly from the store, not the wall clock, so a
    // rerun over the same input serializes identically.
    Ok(ProcessorOutput {
        processor_version: PROCESSOR_VERSION,
        formula_version: config.version,
        generated_at_unix_ms,
        event_count: episodes.iter().map(|episode| episode.event_count).sum(),
        dialogue_turns: turns,
        episodes,
    })
}

fn attach_activity(
    episodes: &mut [EpisodeSummary],
    timers: &[(String, i64, i64)],
    pauses: &[(i64, i64)],
) {
    let margin = crate::activity::ATTACH_MARGIN_MS;
    let mut previous_end = i64::MIN;
    let mut episodes = episodes.iter_mut().peekable();
    while let Some(episode) = episodes.next() {
        let start = episode
            .started_at_unix_ms
            .saturating_sub(margin)
            .max(previous_end);
        let end = episode.ended_at_unix_ms.saturating_add(margin);
        let end = episodes.peek().map_or(end, |next| {
            end.min(
                episode.ended_at_unix_ms + (next.started_at_unix_ms - episode.ended_at_unix_ms) / 2,
            )
        });
        previous_end = end;
        let mut millis = std::collections::BTreeMap::<String, i64>::new();
        for (kind, began, finished) in timers {
            let from = (*began).max(start);
            let to = (*finished).min(end);
            if from >= to {
                continue;
            }
            let paused: i64 = pauses
                .iter()
                .map(|&(pause_start, pause_end)| {
                    to.min(pause_end)
                        .saturating_sub(from.max(pause_start))
                        .max(0)
                })
                .sum();
            *millis.entry(kind.clone()).or_default() += (to - from - paused).max(0);
        }
        episode.activity_seconds = millis
            .into_iter()
            .filter(|(_, elapsed)| *elapsed > 0)
            .map(|(kind, elapsed)| (kind, (elapsed / 1_000) as u64))
            .collect();
    }
}

/// Load the versioned policy checked into the project. Falling back to the
/// compiled defaults keeps existing installations usable until they opt in;
/// an explicitly supplied but invalid policy is always an error so a score is
/// never silently computed under a different policy than the reviewer sees.
fn load_formula(root: &Path) -> io::Result<FormulaConfig> {
    let path = root.join("formula.toml");
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "formula.toml must be a regular file, not a link or special file",
            ));
        }
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(FormulaConfig::default());
        }
        Err(error) => return Err(error),
    };
    let file = fs::File::open(&path)?;
    if !state::path_matches_open_file(&path, &file)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "formula.toml changed while it was being opened",
        ));
    }
    let mut source = String::new();
    file.take(1_048_577).read_to_string(&mut source)?;
    if source.len() > 1_048_576 || metadata.len() > 1_048_576 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "formula.toml exceeds the 1 MiB limit",
        ));
    }
    toml::from_str(&source).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid {}: {error}", path.display()),
        )
    })
}

pub fn process_and_write(root: &Path) -> io::Result<ProcessorOutput> {
    let output = process(root)?;
    state::write_state_file(
        root,
        "dialogue-summary.json",
        &serde_json::to_vec_pretty(&output).map_err(io::Error::other)?,
    )?;
    // The sync API consumes these derived session rollups. They intentionally
    // contain no paths, prompt/reply text, tool output, or raw harness IDs.
    let sync_episodes = output
        .episodes
        .iter()
        .map(|episode| {
            let transcript_turns = output
                .dialogue_turns
                .iter()
                .filter(|turn| turn.episode_id == episode.episode_id)
                .map(|turn| {
                    serde_json::json!({
                        "event_id": turn.event_id.0,
                        "user_act": turn.user_act,
                        "act_confidence_permille": turn.act_confidence_permille,
                        "new_information": turn.new_information,
                        "prompt_length_bucket": turn.prompt_length_bucket,
                        "fullcaps": turn.fullcaps,
                        "answers_question": turn.answers_question,
                        "agent_state": turn.agent_state,
                        "verification": turn.verification,
                        "files_changed_bucket": turn.files_changed_bucket,
                        "tool_errors": turn.tool_errors.min(u16::from(u8::MAX)),
                        "reason_codes": turn.reason_codes,
                    })
                })
                .collect::<Vec<_>>();
            serde_json::json!({
                "formula_version": output.formula_version,
                "started_at": episode.started_at_unix_ms,
                "ended_at": episode.ended_at_unix_ms,
                "session": episode.episode_id,
                "session_group": episode.session_group,
                "attempts": episode.attempts,
                "harness": episode.agent_name,
                "session_titles": episode.session_titles,
                "pesdo_score_permille": episode.pesdo_score_permille,
                "distinct_signatures": [],
                "files_touched": [],
                "human_edit_seconds": episode.human_active_millis / 1_000,
                "agent_edit_seconds": episode.attended_agent_millis / 1_000,
                "activity_seconds": episode.activity_seconds,
                "resolved": episode.resolved,
                "credited_seconds": episode.credited_millis / 1_000,
                // Over the server's limit the session syncs as client-reported.
                "credit_timeline": (episode.credit_timeline.len()
                    <= hackai_schema::routes::MAX_CREDIT_EVENTS)
                    .then_some(&episode.credit_timeline),
                "buckets": [],
                // A derived turn trace only: no prompt/reply text, code,
                // paths, tool output, or raw harness session ids.
                "transcript_turns": transcript_turns,
            })
        })
        .collect::<Vec<_>>();
    state::write_state_file(
        root,
        "episodes.json",
        &serde_json::to_vec_pretty(&sync_episodes).map_err(io::Error::other)?,
    )?;
    Ok(output)
}

fn agent_name(events: &[NormalizedEvent<String, String>]) -> &'static str {
    match events
        .iter()
        .find(|event| event.role == ActorRole::Agent || event.kind == EventKind::PromptSubmitted)
        .map(|event| event.source)
    {
        Some(EventSource::ClaudeCode) => "Claude Code",
        Some(EventSource::Codex) => "Codex",
        Some(EventSource::OpenCode) => "OpenCode",
        Some(EventSource::Gemini) => "Gemini CLI",
        Some(EventSource::Aider) => "Aider",
        Some(EventSource::QwenCode) => "Qwen Code",
        Some(EventSource::KimiCode) => "Kimi Code",
        Some(EventSource::ZCode) => "Zed",
        Some(EventSource::Copilot) => "GitHub Copilot",
        Some(EventSource::Cursor) => "Cursor",
        Some(EventSource::Antigravity) => "Antigravity",
        Some(EventSource::Cline) => "Cline",
        Some(EventSource::Windsurf) => "Windsurf",
        Some(EventSource::Amp) => "Amp",
        Some(EventSource::Acp) => "ACP",
        Some(EventSource::ManualCli) | None => "Your coding agent",
    }
}

/// Map grounded, privacy-safe episode signals to the formula's PESD factors.
/// O is a submission gate, not a per-session penalty, so local progress uses
/// the active gate value (1000) until a submission verifier says otherwise.
fn episode_pesdo_score(
    events: &[NormalizedEvent<String, String>],
    turns: &[DialogueTurn],
    accounting: &hackai_scorer::TimeAccounting,
    process_delta: i32,
    config: &FormulaConfig,
) -> u16 {
    let has_human_prompt = events
        .iter()
        .any(|event| event.kind == EventKind::PromptSubmitted && event.role == ActorRole::Human);
    if config.version >= 2
        && !has_human_prompt
        && accounting.human_active_millis == 0
        && !events.iter().any(|event| {
            event.role == ActorRole::Human
                && matches!(event.kind, EventKind::GitCommit | EventKind::HumanEdit)
        })
    {
        return 0;
    }
    let presence = if accounting.union_millis == 0 {
        if config.version >= 4 {
            700
        } else if has_human_prompt {
            900
        } else {
            700
        }
    } else if accounting.human_active_millis == 0 && has_human_prompt {
        // Without an activity stream, a prompt proves interaction, not how
        // long the person was present. Keep legacy replay stable, but use the
        // conservative baseline for new formula versions.
        if config.version >= 4 { 700 } else { 900 }
    } else {
        u16::try_from(
            accounting
                .human_active_millis
                .saturating_mul(1_000)
                .checked_div(accounting.union_millis)
                .unwrap_or(0),
        )
        .unwrap_or(1_000)
        // Transcript sampling can undercount a person's offline review time.
        // Do not turn that missing observation into a punishment.
        .clamp(700, 1_000)
    };
    let human_evidence = events
        .iter()
        .filter(|event| {
            matches!(event.kind, EventKind::HumanEdit | EventKind::GitCommit)
                && event.role == ActorRole::Human
        })
        .count();
    let evidence = match human_evidence {
        0 if has_human_prompt && config.version >= 4 => 650,
        0 if has_human_prompt => 900,
        0 if config.version >= 4 => 500,
        0 => 750,
        1 => 950,
        _ => 1_000,
    };
    let specification = if turns.is_empty() {
        800
    } else {
        let total: u32 = turns
            .iter()
            .map(|turn| {
                let information_score = match turn.new_information {
                    InformationBucket::High => 1_000,
                    InformationBucket::Medium => 925,
                    InformationBucket::Low => 850,
                    InformationBucket::None => 800,
                };
                // Directing scope or resolving an agent question is grounded
                // orchestration even when a harness exposes too little text
                // metadata to recognize a file/error anchor.
                let act_score = match turn.user_act {
                    UserAct::Specify => 1_000,
                    UserAct::Steer => 950,
                    UserAct::Decide => 900,
                    UserAct::ReportFailure if !turn.context.is_contextless() => 900,
                    UserAct::ReportFailure => 700,
                    UserAct::Nudge | UserAct::Approve => 750,
                    UserAct::Interrupt | UserAct::AskToUnderstand | UserAct::Meta => 800,
                    UserAct::RejectOrRevert => 900,
                };
                if config.version >= 3 {
                    (information_score * 2 + act_score) / 3
                } else {
                    information_score.max(act_score)
                }
            })
            .sum();
        u16::try_from(total / u32::try_from(turns.len()).unwrap_or(1)).unwrap_or(500)
    };
    // D is neutral unless a grounded transition rule observes a repetition or
    // rubber-stamp pattern. Absence of review telemetry is not a penalty.
    let diligence = (1_000_i32 + process_delta.saturating_mul(10)).clamp(600, 1_000) as u16;
    let factors = PesdoFactors {
        presence,
        evidence,
        specification,
        diligence,
    };
    u16::try_from(score_pesdo(1_000, factors, true, config.pesdo)).unwrap_or(1_000)
}

fn read_events(root: &Path) -> io::Result<Vec<NormalizedEvent<String, String>>> {
    let mut events: Vec<NormalizedEvent<String, String>> = if let Some(database) =
        state::open_event_store_readonly(root)?
    {
        let mut statement = database
            .prepare("SELECT payload_json FROM normalized_events ORDER BY occurred_at_ms, event_id")
            .map_err(|error| io::Error::other(format!("read event store: {error}")))?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|error| io::Error::other(format!("query event store: {error}")))?;
        rows.map(|row| {
            let payload =
                row.map_err(|error| io::Error::other(format!("read event row: {error}")))?;
            serde_json::from_str(&payload)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        })
        .collect::<io::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };

    // Native hooks are the live path for several harnesses. Fold their
    // privacy-safe local records into the same derived timeline so a hooks
    // only project gets sessions and turns, not just detached telemetry rows.
    let imported_sessions: std::collections::HashSet<_> = events
        .iter()
        .map(|event| {
            (
                event.source,
                imported_session_id(event.source, &event.session),
            )
        })
        .collect();
    let mut hook_events = read_hook_events(root)?;
    hook_events
        .retain(|event| !imported_sessions.contains(&(event.source, event.session.as_str())));
    drop(imported_sessions);
    events.extend(hook_events);
    events.sort_by_key(|event| (event.occurred_at.0, event.id.0.clone()));
    Ok(events)
}

/// Imports name Codex sessions after the file (`rollout-<date>-<uuid>`), while
/// hooks report the bare ID. Compare on the ID so a session seen by both is
/// credited once. The stored name stays as is: changing it would duplicate
/// episodes that were already synced.
fn imported_session_id(source: EventSource, session: &str) -> &str {
    if source != EventSource::Codex {
        return session;
    }
    session
        .strip_prefix("rollout-")
        .and_then(|rest| rest.get(rest.len().checked_sub(36)?..))
        .unwrap_or(session)
}

fn read_hook_events(root: &Path) -> io::Result<Vec<NormalizedEvent<String, String>>> {
    use hackai_schema::{PromptFeatures, ToolFeatures, UnixMillis};
    use serde_json::Value;

    let mut events = Vec::new();
    let project = root
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("local-project")
        .to_owned();

    for (file, is_prompt) in [
        ("prompt-events.jsonl", true),
        ("harness-events.jsonl", false),
    ] {
        let Some(contents) = state::read_state_bytes(root, file, 536_870_912)? else {
            continue;
        };
        for (line_number, line) in contents.split(|byte| *byte == b'\n').enumerate() {
            let value: Value = match serde_json::from_slice(line) {
                Ok(value) => value,
                Err(_) => continue,
            };
            let Some(harness) = value.get("harness").and_then(Value::as_str) else {
                continue;
            };
            let Some(source) = hook_source(harness) else {
                continue;
            };
            let Some(timestamp) = value.get("occurred_at_unix_ms").and_then(Value::as_i64) else {
                continue;
            };
            let source_session = value
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let session = if source_session == "unknown" {
                format!("unknown-{timestamp}")
            } else {
                source_session.to_owned()
            };
            let (kind, role, prompt, tool) =
                if is_prompt {
                    let prompt = value.get("prompt_features").and_then(|features| {
                        serde_json::from_value::<PromptFeatures>(features.clone()).ok()
                    });
                    (EventKind::PromptSubmitted, ActorRole::Human, prompt, None)
                } else {
                    let name = value
                        .get("event")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    let outcome = value
                        .get("outcome")
                        .and_then(Value::as_str)
                        .unwrap_or("observed");
                    let category = value
                        .get("tool_category")
                        .and_then(Value::as_str)
                        .unwrap_or("other");
                    let mapped = match name {
                        "pre-tool" | "tool-before" | "pre-invocation" => {
                            Some((EventKind::ToolStarted, ActorRole::Agent))
                        }
                        "post-tool" | "tool-after" | "post-write-code" | "tool-failure" => {
                            Some((EventKind::ToolFinished, ActorRole::Agent))
                        }
                        "turn-end" | "session-end" | "stop" => {
                            Some((EventKind::SessionEnded, ActorRole::Agent))
                        }
                        "user-prompt" | "prompt" => {
                            Some((EventKind::PromptSubmitted, ActorRole::Human))
                        }
                        _ => None,
                    };
                    let Some((kind, role)) = mapped else { continue };
                    let tool = matches!(kind, EventKind::ToolStarted | EventKind::ToolFinished)
                        .then(|| ToolFeatures {
                            class: hook_tool_class(category),
                            started_at: UnixMillis(timestamp),
                            finished_at: matches!(kind, EventKind::ToolFinished)
                                .then_some(UnixMillis(timestamp)),
                            exit_code: (outcome == "error").then_some(1),
                            error_signature: None,
                            is_steering: false,
                            output_low_entropy: false,
                        });
                    (kind, role, None, tool)
                };
            let id_source = value.get("prompt_id").and_then(Value::as_str).unwrap_or("");
            let mut hasher = Sha256::new();
            hasher.update(harness.as_bytes());
            hasher.update(session.as_bytes());
            hasher.update(timestamp.to_le_bytes());
            hasher.update((line_number as u64).to_le_bytes());
            hasher.update(id_source.as_bytes());
            let id = format!("hook-{}", hex::encode(hasher.finalize()));
            events.push(NormalizedEvent {
                schema_version: 1,
                id: EventId(id),
                occurred_at: UnixMillis(timestamp),
                kind,
                role,
                source,
                project: project.clone(),
                session,
                rel_path: None,
                prompt,
                tool,
                change: None,
                commit: None,
            });
        }
    }
    Ok(events)
}

fn hook_source(harness: &str) -> Option<EventSource> {
    Some(match harness {
        "claude-code" => EventSource::ClaudeCode,
        "codex" => EventSource::Codex,
        "opencode" => EventSource::OpenCode,
        "gemini" | "gemini-cli" => EventSource::Gemini,
        "aider" => EventSource::Aider,
        "copilot" => EventSource::Copilot,
        "cursor" => EventSource::Cursor,
        "antigravity" => EventSource::Antigravity,
        "cline" | "roo" => EventSource::Cline,
        "windsurf" => EventSource::Windsurf,
        "amp" => EventSource::Amp,
        "acp" => EventSource::Acp,
        _ => return None,
    })
}

fn hook_tool_class(category: &str) -> ToolClass {
    match category {
        "test" => ToolClass::Test,
        "lint" => ToolClass::Lint,
        "build" => ToolClass::Build,
        "edit" => ToolClass::FileWrite,
        "read" => ToolClass::FileRead,
        "subagent" => ToolClass::Other,
        _ => ToolClass::Other,
    }
}

fn read_latest_timestamp(root: &Path) -> io::Result<i64> {
    let Some(database) = state::open_event_store_readonly(root)? else {
        return Ok(0);
    };
    database
        .query_row(
            "SELECT COALESCE(MAX(occurred_at_ms), 0) FROM normalized_events",
            [],
            |row| row.get(0),
        )
        .map_err(|error| io::Error::other(format!("read event store: {error}")))
}

/// Build a minimal agent reply summary for context detection.
/// Returns (had_plan, had_explanation, asked_question, claimed_done, tool_error_count, loop_signals)
fn analyze_agent_reply(
    events: &[&NormalizedEvent<String, String>],
) -> (bool, bool, bool, bool, u16, bool) {
    let mut had_plan = false;
    let mut had_explanation = false;
    let mut asked_question = false;
    let mut tool_error_count = 0u16;
    let mut saw_tool_result = false;

    for event in events {
        // Look for tool calls that indicate planning/explanation
        if let Some(tool) = &event.tool {
            if tool.class == ToolClass::Other {
                // Many harnesses use "Other" for TodoWrite, planning tools
                had_plan = true;
            }
            if matches!(
                tool.class,
                ToolClass::Test | ToolClass::Build | ToolClass::Lint
            ) {
                saw_tool_result = true;
                if tool.exit_code.is_some_and(|c| c != 0) {
                    tool_error_count = tool_error_count.saturating_add(1);
                }
            }
        }
        // Annotation events may carry agent text summaries
        if event.kind == EventKind::Annotation {
            had_explanation = true;
            // Check if agent asked a question (annotation text ends with ?)
            // We can't access raw text, but we can infer from the event structure
            // If the annotation is the last agent event and contains question indicators
        }
    }

    // Detect if agent asked a question by checking the last agent annotation
    // We check if the last agent event was an annotation and the one before that was a tool result
    let agent_events: Vec<_> = events
        .iter()
        .filter(|e| e.role == ActorRole::Agent)
        .collect();
    if let Some(last_agent) = agent_events.last()
        && last_agent.kind == EventKind::Annotation
    {
        // If the agent's last action was an annotation (not a tool),
        // it likely means they were responding/asking rather than acting
        asked_question = true;
    }

    // Detect looping: same tool class failing repeatedly
    let mut tool_class_counts: HashMap<ToolClass, u16> = HashMap::new();
    for event in events {
        if let Some(tool) = &event.tool
            && matches!(
                tool.class,
                ToolClass::Test | ToolClass::Build | ToolClass::Lint
            )
            && tool.exit_code.is_some_and(|c| c != 0)
        {
            *tool_class_counts.entry(tool.class).or_default() += 1;
        }
    }
    let looping = tool_class_counts.values().any(|&c| c >= 2);

    // Heuristic: if agent ran tools and then stopped without errors, likely claimed done
    let had_tool_activity = events.iter().any(|e| e.tool.is_some());
    let no_errors = tool_error_count == 0;
    let claimed_done = had_tool_activity && no_errors && saw_tool_result;

    (
        had_plan,
        had_explanation,
        asked_question,
        claimed_done,
        tool_error_count,
        looping,
    )
}

/// Determine agent state from tool events
fn determine_agent_state(
    events: &[&NormalizedEvent<String, String>],
) -> (AgentState, VerificationState, u8, u16, Vec<String>) {
    if !events.iter().any(|event| event.role == ActorRole::Agent) {
        return (
            AgentState::AwaitingResponse,
            VerificationState::Unverified,
            0,
            0,
            vec!["NO_AGENT_RESPONSE_RECORDED".into()],
        );
    }
    let tool_errors = u16::try_from(
        events
            .iter()
            .filter(|event| {
                event
                    .tool
                    .as_ref()
                    .and_then(|tool| tool.exit_code)
                    .is_some_and(|code| code != 0)
            })
            .count(),
    )
    .unwrap_or(u16::MAX);

    let writes = events
        .iter()
        .filter(|event| {
            event.tool.as_ref().is_some_and(|tool| {
                matches!(tool.class, ToolClass::FileWrite | ToolClass::FilePatch)
            })
        })
        .count();

    let files_changed_bucket = u8::try_from(writes.min(255)).unwrap_or(u8::MAX);

    // Track failures since the last successful check of the same class.
    let mut failures: HashMap<ToolClass, u16> = HashMap::new();
    let mut has_green = false;
    for event in events {
        if let Some(tool) = &event.tool
            && matches!(
                tool.class,
                ToolClass::Test | ToolClass::Build | ToolClass::Lint
            )
            && let Some(code) = tool.exit_code
        {
            if code == 0 {
                failures.remove(&tool.class);
                has_green = true;
            } else {
                let count = failures.entry(tool.class).or_default();
                *count = count.saturating_add(1);
            }
        }
    }
    let has_red = !failures.is_empty();
    let looping = failures.values().any(|&count| count >= 2);

    if looping {
        return (
            AgentState::Looping,
            VerificationState::Red,
            files_changed_bucket,
            tool_errors,
            vec!["REPEATED_FAILURE".into()],
        );
    }

    if has_red {
        return (
            AgentState::EditedRed,
            VerificationState::Red,
            files_changed_bucket,
            tool_errors,
            vec!["VERIFICATION_RED".into()],
        );
    }

    if writes > 0 && has_green {
        return (
            AgentState::EditedGreen,
            VerificationState::Green,
            files_changed_bucket,
            tool_errors,
            vec!["EDIT_VERIFIED_GREEN".into()],
        );
    }

    if writes > 0 {
        // Check if agent claimed done (no more tool activity after writes)
        let last_tool_idx = events.iter().rposition(|e| e.tool.is_some());
        let claimed_done = last_tool_idx.is_some_and(|idx| {
            events[idx + 1..]
                .iter()
                .all(|e| !matches!(e.kind, EventKind::ToolStarted | EventKind::ToolFinished))
        });

        if claimed_done {
            return (
                AgentState::ClaimedDoneUnverified,
                VerificationState::Unverified,
                files_changed_bucket,
                tool_errors,
                vec!["CLAIMED_DONE_UNVERIFIED".into()],
            );
        }

        return (
            AgentState::EditedUnverified,
            VerificationState::Unverified,
            files_changed_bucket,
            tool_errors,
            vec!["EDIT_UNVERIFIED".into()],
        );
    }

    if tool_errors > 0 {
        return (
            AgentState::ToolError,
            VerificationState::NotApplicable,
            0,
            tool_errors,
            vec!["TOOL_ERROR".into()],
        );
    }

    // Check for planning/explanation signals
    let had_plan = events.iter().any(|e| {
        e.kind == EventKind::ToolStarted
            && e.tool.as_ref().is_some_and(|t| t.class == ToolClass::Other)
    });
    let had_explanation = events.iter().any(|e| e.kind == EventKind::Annotation);

    if had_plan {
        return (
            AgentState::Planned,
            VerificationState::NotApplicable,
            0,
            0,
            vec!["PLAN_EMITTED".into()],
        );
    }

    if had_explanation {
        return (
            AgentState::Explained,
            VerificationState::NotApplicable,
            0,
            0,
            vec!["EXPLANATION_EMITTED".into()],
        );
    }

    // Check if agent asked a question (hard without raw text)
    // Heuristic: agent turn with no tools and no edits
    let agent_turns: Vec<_> = events
        .iter()
        .filter(|e| e.role == ActorRole::Agent)
        .collect();
    if let Some(last_agent) = agent_turns.last()
        && last_agent.tool.is_none()
        && writes == 0
    {
        return (
            AgentState::Asked,
            VerificationState::NotApplicable,
            0,
            0,
            vec!["AGENT_ASKED_QUESTION".into()],
        );
    }

    (
        AgentState::Blocked,
        VerificationState::NotApplicable,
        0,
        0,
        vec![],
    )
}

/// Detect failure report context vector from prompt features.
/// Since we don't have raw prompt text, we infer from:
/// - is_hypothesis + has_code_fence -> likely has evidence (error text/diff)
/// - char_len > 200 -> likely has expectation/location
/// - is_low_effort -> likely contextless
fn detect_failure_context(prompt: Option<&hackai_schema::PromptFeatures>) -> FailureContext {
    let Some(features) = prompt else {
        return FailureContext::default();
    };

    // Evidence: pasted error, stack trace, diff, or code fence with error-like content
    let evidence = features.has_code_fence || features.char_len > 500;

    // Expectation: hypothesis-style prompt usually states what should happen
    let expectation = features.is_hypothesis && features.char_len > 100;

    // Location: mentions file paths, line numbers, function names
    // We can't detect this without raw text, but is_hypothesis often includes it
    let location = features.is_hypothesis && features.char_len > 200;

    FailureContext {
        evidence,
        expectation,
        location,
    }
}

/// Bucket the latency from previous agent turn end to this prompt.
fn latency_bucket(prev_agent_end_ms: Option<i64>, prompt_ms: i64) -> u8 {
    let Some(prev_end) = prev_agent_end_ms else {
        return u8::MAX;
    };
    let gap_ms = prompt_ms.saturating_sub(prev_end);
    match gap_ms {
        0..=5_000 => 0,         // Immediate (<5s)
        5_001..=30_000 => 1,    // Quick (5-30s)
        30_001..=120_000 => 2,  // Normal (30s-2m)
        120_001..=600_000 => 3, // Slow (2-10m)
        _ => 4,                 // Long (>10m)
    }
}

fn label_episode(
    events: &[NormalizedEvent<String, String>],
    episode_id: &str,
    version: u16,
) -> Vec<DialogueTurn> {
    let mut turns = Vec::new();
    #[derive(Default)]
    struct SessionDialogue<'a> {
        events_since_prompt: Vec<&'a NormalizedEvent<String, String>>,
        previous_prompt: Option<EventId>,
    }

    let mut sessions = HashMap::<_, SessionDialogue<'_>>::new();
    for (event_index, event) in events.iter().enumerate() {
        let session = sessions
            .entry((event.source, event.session.as_str()))
            .or_default();
        let since_prompt = &mut session.events_since_prompt;
        if event.kind != EventKind::PromptSubmitted || event.role != ActorRole::Human {
            since_prompt.push(event);
            continue;
        }

        // Analyze the agent's reply since the last prompt
        let (_, _, agent_asked_question, _, _, _) = analyze_agent_reply(since_prompt);

        // Now get the refined agent state with verification
        let (refined_agent_state, verification, ..) = determine_agent_state(since_prompt);

        let prompt = event.prompt.as_ref();

        // Classify user act with full enum
        let user_act = classify_user_act(
            prompt,
            refined_agent_state,
            verification,
            agent_asked_question,
        );

        let confidence = confidence_for_act(user_act, prompt);

        // Context vector for failure reports
        let context = if matches!(user_act, UserAct::ReportFailure) {
            detect_failure_context(prompt)
        } else {
            FailureContext::default()
        };

        // Information bucket
        let new_information = information_bucket(prompt);

        // Prompt length bucket
        let prompt_length_bucket = prompt_length_bucket(prompt);

        let fullcaps = prompt.is_some_and(|features| features.fullcaps);

        // Answers question
        let answers_question = matches!(refined_agent_state, AgentState::Asked);

        let response_events: Vec<_> = events[event_index + 1..]
            .iter()
            .take_while(|next| {
                !(next.kind == EventKind::PromptSubmitted
                    && next.role == ActorRole::Human
                    && next.source == event.source
                    && next.session == event.session)
            })
            .filter(|next| next.source == event.source && next.session == event.session)
            .collect();
        let (
            response_state,
            response_verification,
            response_files,
            response_errors,
            response_reasons,
        ) = determine_agent_state(&response_events);

        let last_agent_end = since_prompt
            .iter()
            .rev()
            .find(|event| event.role == ActorRole::Agent)
            .map(|event| {
                event
                    .tool
                    .as_ref()
                    .and_then(|tool| tool.finished_at)
                    .unwrap_or(event.occurred_at)
                    .0
            });
        let latency_bucket = latency_bucket(last_agent_end, event.occurred_at.0);

        turns.push(DialogueTurn {
            event_id: event.id.clone(),
            reply_to: session.previous_prompt.clone(),
            episode_id: episode_id.to_owned(),
            rule_version: version,
            user_act,
            act_confidence_permille: confidence,
            context,
            new_information,
            prompt_length_bucket,
            fullcaps,
            answers_question,
            latency_bucket,
            agent_state: response_state,
            verification: response_verification,
            files_changed_bucket: response_files,
            tool_errors: response_errors,
            reason_codes: response_reasons,
        });

        session.previous_prompt = Some(event.id.clone());
        since_prompt.clear();
    }
    turns
}

fn classify_user_act(
    prompt: Option<&hackai_schema::PromptFeatures>,
    agent_state: AgentState,
    _verification: VerificationState,
    agent_asked_question: bool,
) -> UserAct {
    let Some(features) = prompt else {
        return UserAct::Specify;
    };

    // Approval responses
    if features.is_approval {
        return UserAct::Approve;
    }

    // Low effort / nudge
    if features.is_low_effort {
        return UserAct::Nudge;
    }

    // Short prompts after agent error -> likely ReportFailure or Nudge
    if features.char_len < 100
        && matches!(
            agent_state,
            AgentState::EditedRed | AgentState::ToolError | AgentState::ClaimedDoneUnverified
        )
    {
        // If contextless (short, no code fence, no hypothesis) -> ReportFailure
        if !features.has_code_fence && !features.is_hypothesis {
            return UserAct::ReportFailure;
        }
        return UserAct::Nudge;
    }

    // Answering agent's question
    if agent_asked_question {
        return UserAct::Decide;
    }

    // After agent error with context (code fence, hypothesis) -> Steer
    if matches!(agent_state, AgentState::EditedRed | AgentState::ToolError) {
        if features.has_code_fence || features.is_hypothesis {
            return UserAct::Steer;
        }
        // Contextless failure already handled above for short prompts
        return UserAct::ReportFailure;
    }

    // After agent claimed done but unverified -> Steer or ReportFailure
    if matches!(agent_state, AgentState::ClaimedDoneUnverified) {
        if features.is_hypothesis || features.has_code_fence {
            return UserAct::Steer;
        }
        return UserAct::ReportFailure;
    }

    // After agent explained/planned -> Steer or Decide
    if matches!(agent_state, AgentState::Planned | AgentState::Explained) {
        if features.is_hypothesis {
            return UserAct::Steer;
        }
        return UserAct::Decide;
    }

    // After agent asked -> Decide
    if matches!(agent_state, AgentState::Asked) {
        return UserAct::Decide;
    }

    // Default: Specify (new task, detailed prompt)
    UserAct::Specify
}

fn confidence_for_act(act: UserAct, prompt: Option<&hackai_schema::PromptFeatures>) -> u16 {
    match act {
        UserAct::Specify => {
            if prompt.is_some_and(|p| p.char_len > 200 && p.is_hypothesis) {
                800
            } else {
                500
            }
        }
        UserAct::Nudge => 700,
        UserAct::ReportFailure => {
            if prompt.is_some_and(|p| p.has_code_fence || p.is_hypothesis) {
                800
            } else {
                600
            }
        }
        UserAct::Steer => 750,
        UserAct::Decide => 800,
        UserAct::Approve => 900,
        UserAct::RejectOrRevert => 700,
        UserAct::Interrupt => 600,
        UserAct::AskToUnderstand => 600,
        UserAct::Meta => 500,
    }
}

fn information_bucket(prompt: Option<&hackai_schema::PromptFeatures>) -> InformationBucket {
    match prompt {
        Some(features)
            if features.has_attachment
                || features.has_code_fence
                // Long, structured specifications are information-rich even
                // when the client has no code fence (common in Codex/Claude
                // planning turns). The threshold is calibrated locally from
                // the user's feature distribution; no prompt text is stored.
                || features.char_len > 2_000
                || (features.is_hypothesis && features.char_len > 800) =>
        {
            InformationBucket::High
        }
        Some(features) if features.is_hypothesis || features.char_len > 200 => {
            InformationBucket::Medium
        }
        Some(features) if features.char_len > 0 && !features.is_low_effort => {
            InformationBucket::Low
        }
        _ => InformationBucket::None,
    }
}

fn prompt_length_bucket(prompt: Option<&hackai_schema::PromptFeatures>) -> u8 {
    match prompt.map_or(0, |features| features.char_len) {
        0 => 0,
        1..=40 => 1,
        41..=200 => 2,
        201..=800 => 3,
        _ => 4,
    }
}

fn outcome(events: &[NormalizedEvent<String, String>]) -> Outcome {
    let has_red = events.iter().any(|event| {
        event.tool.as_ref().is_some_and(|tool| {
            matches!(
                tool.class,
                ToolClass::Test | ToolClass::Build | ToolClass::Lint
            ) && tool.exit_code.is_some_and(|code| code != 0)
        })
    });
    if has_red {
        return Outcome::EndedRed;
    }
    let committed = events
        .iter()
        .any(|event| event.kind == EventKind::GitCommit);
    let green = events.iter().any(|event| {
        event.tool.as_ref().is_some_and(|tool| {
            matches!(
                tool.class,
                ToolClass::Test | ToolClass::Build | ToolClass::Lint
            ) && tool.exit_code == Some(0)
        })
    });
    if committed && green {
        Outcome::Shipped
    } else {
        Outcome::Unverified
    }
}

fn episode_id_for_group(session: &str) -> String {
    episode_id(session, 0)
}

fn episode_id(session: &str, started_at: i64) -> String {
    let mut hasher = Sha256::new();
    hasher.update(session.as_bytes());
    hasher.update(started_at.to_le_bytes());
    format!("ep-{}", hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::{
        classify_user_act, detect_failure_context, determine_agent_state, imported_session_id,
        information_bucket, load_formula,
    };
    use hackai_schema::{
        ActorRole, AgentState, EventId, EventKind, EventSource, NormalizedEvent, PromptFeatures,
        ToolClass, ToolFeatures, UnixMillis, UserAct, VerificationState,
    };
    use hackai_scorer::{FormulaConfig, OutcomeMode};
    use std::io;

    #[test]
    fn imported_sessions_compare_by_harness_id() {
        let id = "01a217ef-c31f-75c3-a9af-fd9ea988f729";
        let codex = format!("rollout-2026-11-26T18-28-38-{id}");
        assert_eq!(imported_session_id(EventSource::Codex, &codex), id);
        assert_eq!(imported_session_id(EventSource::Codex, id), id);
        assert_eq!(imported_session_id(EventSource::ClaudeCode, id), id);
    }

    fn event(kind: EventKind) -> NormalizedEvent<String, String> {
        NormalizedEvent {
            schema_version: 1,
            id: EventId("event".into()),
            occurred_at: UnixMillis(1),
            kind,
            role: ActorRole::Agent,
            source: EventSource::Codex,
            project: "project".into(),
            session: "session".into(),
            rel_path: None,
            prompt: None,
            tool: None,
            change: None,
            commit: None,
        }
    }

    #[test]
    fn interleaved_harness_sessions_keep_separate_prompt_chains() {
        let mut first = event(EventKind::PromptSubmitted);
        first.role = ActorRole::Human;
        first.id = EventId("a-first".into());
        let mut other = first.clone();
        other.id = EventId("b-first".into());
        other.session = "another-session".into();
        let mut reply = event(EventKind::ToolFinished);
        reply.session = first.session.clone();
        reply.occurred_at = UnixMillis(2_000);
        let mut last = first.clone();
        last.id = EventId("a-last".into());
        last.occurred_at = UnixMillis(3_000);
        let turns = super::label_episode(&[first, reply, other, last], "episode", 3);
        assert_eq!(turns[1].reply_to, None);
        assert_eq!(turns[1].latency_bucket, u8::MAX);
        assert_eq!(turns[2].reply_to, Some(EventId("a-first".into())));
        assert_eq!(turns[2].latency_bucket, 0);
    }

    #[test]
    fn unverified_write_stays_unverified() {
        let mut write = event(EventKind::ToolFinished);
        write.tool = Some(ToolFeatures {
            class: hackai_schema::ToolClass::FileWrite,
            started_at: UnixMillis(1),
            finished_at: Some(UnixMillis(2)),
            exit_code: Some(0),
            error_signature: None,
            is_steering: false,
            output_low_entropy: false,
        });
        let (state, verification, ..) = determine_agent_state(&[&write]);
        // With a single write and no follow-up tools, agent claims done
        assert_eq!(state, hackai_schema::AgentState::ClaimedDoneUnverified);
        assert_eq!(verification, hackai_schema::VerificationState::Unverified);
    }

    #[test]
    fn turns_summarize_the_agent_response_after_the_prompt() {
        let mut prompt = event(EventKind::PromptSubmitted);
        prompt.role = ActorRole::Human;
        prompt.prompt = Some(PromptFeatures {
            char_len: 80,
            has_attachment: false,
            has_code_fence: false,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: false,
            is_low_effort: false,
        });
        let mut write = event(EventKind::ToolFinished);
        write.role = ActorRole::Agent;
        write.occurred_at = UnixMillis(2);
        write.tool = Some(ToolFeatures {
            class: ToolClass::FileWrite,
            started_at: UnixMillis(1),
            finished_at: Some(UnixMillis(2)),
            exit_code: None,
            error_signature: None,
            is_steering: false,
            output_low_entropy: false,
        });
        let mut end = event(EventKind::SessionEnded);
        end.role = ActorRole::Agent;
        end.occurred_at = UnixMillis(3);
        let turns = super::label_episode(&[prompt, write, end], "episode", 4);
        assert_eq!(turns.len(), 1);
        assert_eq!(turns[0].user_act, UserAct::Specify);
        assert_eq!(turns[0].agent_state, AgentState::ClaimedDoneUnverified);
        assert_eq!(turns[0].verification, VerificationState::Unverified);
    }

    #[test]
    fn turn_without_agent_events_is_not_labeled_blocked() {
        let mut prompt = event(EventKind::PromptSubmitted);
        prompt.role = ActorRole::Human;
        let turns = super::label_episode(&[prompt], "episode", 4);
        assert_eq!(turns[0].agent_state, AgentState::AwaitingResponse);
        assert_eq!(turns[0].reason_codes, ["NO_AGENT_RESPONSE_RECORDED"]);
    }

    #[test]
    fn processor_keeps_concurrent_harness_sessions_separate() -> io::Result<()> {
        let root =
            std::env::temp_dir().join(format!("hackai-hook-sessions-{}", uuid::Uuid::new_v4()));
        let directory = crate::state::state_dir(&root);
        std::fs::create_dir_all(&directory)?;
        let mut prompts = String::new();
        let mut hooks = String::new();
        for (harness, session, start) in [
            ("copilot", "session-a", 1_000_i64),
            ("cursor", "session-b", 1_010_i64),
        ] {
            prompts.push_str(&format!(
                "{}\n",
                serde_json::json!({
                    "harness": harness,
                    "event": "user-prompt",
                    "session_id": session,
                    "occurred_at_unix_ms": start,
                    "prompt_features": {
                        "char_len": 80,
                        "has_attachment": false,
                        "has_code_fence": false,
                        "fullcaps": false,
                        "is_approval": false,
                        "is_hypothesis": false,
                        "is_low_effort": false
                    },
                    "signals": {}
                })
            ));
            hooks.push_str(&format!(
                "{}\n{}\n",
                serde_json::json!({
                    "schema_version": 1,
                    "harness": harness,
                    "event": "post-tool",
                    "session_id": session,
                    "occurred_at_unix_ms": start + 150,
                    "tool_category": "edit",
                    "outcome": "observed"
                }),
                serde_json::json!({
                    "schema_version": 1,
                    "harness": harness,
                    "event": "turn-end",
                    "session_id": session,
                    "occurred_at_unix_ms": start + 250,
                    "tool_category": "other",
                    "outcome": "observed"
                })
            ));
        }
        std::fs::write(directory.join("prompt-events.jsonl"), prompts)?;
        std::fs::write(directory.join("harness-events.jsonl"), hooks)?;

        let output = super::process(&root)?;
        assert_eq!(output.episodes.len(), 2);
        assert_eq!(output.episodes[0].agent_name, "GitHub Copilot");
        assert_eq!(output.episodes[1].agent_name, "Cursor");
        assert_eq!(output.dialogue_turns.len(), 2);
        std::fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn information_does_not_need_prompt_text() {
        let features = PromptFeatures {
            char_len: 20,
            has_attachment: false,
            has_code_fence: true,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: false,
            is_low_effort: false,
        };
        assert!(matches!(
            information_bucket(Some(&features)),
            hackai_schema::InformationBucket::High
        ));
    }

    #[test]
    fn classifies_report_failure_contextless() {
        let features = PromptFeatures {
            char_len: 20,
            has_attachment: false,
            has_code_fence: false,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: false,
            is_low_effort: false,
        };
        let act = classify_user_act(
            Some(&features),
            AgentState::EditedRed,
            VerificationState::Red,
            false,
        );
        assert!(matches!(act, UserAct::ReportFailure));
    }

    #[test]
    fn classifies_report_failure_with_context() {
        let features = PromptFeatures {
            char_len: 200,
            has_attachment: false,
            has_code_fence: true,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: true,
            is_low_effort: false,
        };
        let act = classify_user_act(
            Some(&features),
            AgentState::EditedRed,
            VerificationState::Red,
            false,
        );
        // With code fence + hypothesis -> Steer (contextful)
        assert!(matches!(act, UserAct::Steer));
    }

    #[test]
    fn detects_context_vector() {
        let features = PromptFeatures {
            char_len: 300,
            has_attachment: false,
            has_code_fence: true,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: true,
            is_low_effort: false,
        };
        let ctx = detect_failure_context(Some(&features));
        assert!(ctx.evidence);
        assert!(ctx.expectation);
        assert!(ctx.location);
    }

    #[test]
    fn contextless_short_prompt() {
        let features = PromptFeatures {
            char_len: 10,
            has_attachment: false,
            has_code_fence: false,
            fullcaps: false,
            is_approval: false,
            is_hypothesis: false,
            is_low_effort: false,
        };
        let ctx = detect_failure_context(Some(&features));
        assert!(!ctx.evidence);
        assert!(!ctx.expectation);
        assert!(!ctx.location);
        assert!(ctx.is_contextless());
    }

    #[test]
    fn checked_in_formula_is_a_v3_gate_policy() {
        let parsed: Result<FormulaConfig, _> =
            toml::from_str(include_str!("../../../formula.toml"));
        assert!(parsed.is_ok(), "formula.toml must parse");
        if let Ok(config) = parsed {
            assert_eq!(config.version, 4);
            assert_eq!(config.pesdo.outcome.mode, OutcomeMode::Gate);
            assert_eq!(config.transition_rules.len(), 4);
        }
    }

    #[cfg(unix)]
    #[test]
    fn formula_loader_rejects_symlinked_and_oversized_files() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-formula-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root)?;
        let outside = root.join("outside.toml");
        std::fs::write(&outside, "version = 1\n")?;
        std::os::unix::fs::symlink(&outside, root.join("formula.toml"))?;
        assert!(load_formula(&root).is_err());
        std::fs::remove_file(root.join("formula.toml"))?;
        std::fs::write(root.join("formula.toml"), vec![b'x'; 1_048_577])?;
        assert!(load_formula(&root).is_err());
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
}

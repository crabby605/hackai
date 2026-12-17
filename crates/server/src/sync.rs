#![forbid(unsafe_code)]

//! Sync endpoint — pushes local tracking state to the server.
//! Registers the project from the git remote origin and stores annotations,
//! events and derived records from local `.git/hackai/` state.

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Json, Response},
    routing::post,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::AppState;

// This value is deployed with the server, not accepted from the client.
// Can be overridden via ANNOTATION_POLICY_SHA256 env var.
fn annotation_policy_sha256() -> &'static str {
    static SHA: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SHA.get_or_init(|| {
        std::env::var("ANNOTATION_POLICY_SHA256").unwrap_or_else(|_| {
            "ac36dc69ffb032a0a86c0c2123bfdb20df1dcdbe8e7080980f03116e6c4c169d".to_string()
        })
    })
}

#[derive(Deserialize, Clone)]
pub struct SyncCommitClaim {
    pub sha: String,
    pub tree_hash: String,
    pub committed_at_millis: i64,
    pub files_changed: u32,
    pub lines_added: u32,
    pub lines_deleted: u32,
}

#[derive(Deserialize)]
pub struct SyncRequest {
    /// SHA-256 only; policy text is never uploaded.
    pub annotation_policy_sha256: String,
    #[serde(default)]
    pub cli_release_sha256: String,
    #[serde(default)]
    pub adapter_sha256: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub project_name: Option<String>,
    /// Git remote origin URL, e.g. "https://github.com/owner/name.git"
    pub remote_url: Option<String>,
    /// Current HEAD commit SHA
    pub head_sha: Option<String>,
    /// Bounded recent commit claims; messages, authors, paths and code are not accepted.
    #[serde(default)]
    pub commits: Vec<SyncCommitClaim>,
    /// Hash of this sync batch; re-sending the same batch is a no-op.
    #[serde(default)]
    pub batch_id: Option<String>,
    #[serde(default)]
    pub snapshot_at_ms: Option<i64>,
    /// Local annotations to sync
    #[serde(default)]
    pub annotations: Vec<LocalAnnotation>,
    /// Privacy-preserving, locally derived productive-struggle episodes.
    #[serde(default)]
    pub episodes: Vec<LocalEpisode>,
    #[serde(default)]
    pub token_usage: Vec<hackai_schema::SessionTokenUsage>,
    /// Privacy-preserving prompt classifications; raw prompt text is rejected.
    #[serde(default)]
    pub prompt_events: Vec<LocalPromptEvent>,
    #[serde(default)]
    pub harness_events: Vec<LocalHarnessEvent>,
    /// Daily aggregate prompt metrics; raw prompts are never accepted.
    #[serde(default)]
    pub prompt_metrics: Vec<LocalPromptMetric>,
    /// User-opted-in, bounded coaching notes written by the agent locally.
    #[serde(default)]
    pub user_feedback: Vec<LocalUserFeedback>,
    /// SHA-256 digests only; raw hardware identifiers are never accepted.
    #[serde(default)]
    pub hardware_hashes: std::collections::BTreeMap<String, String>,
    #[serde(default = "unknown_environment_class")]
    pub environment_class: String,
}

/// Bounded v2 transport envelope. Each member is processed through the same
/// validation and idempotency path as a single upload, so a retry can safely
/// resend only the batches that did not receive a result.
#[derive(Deserialize)]
pub struct BulkSyncRequest {
    pub batches: Vec<SyncRequest>,
}

#[derive(Deserialize, Clone)]
pub struct LocalAnnotation {
    pub session_key: String,
    pub label: String,
    pub evidence: String,
}

#[derive(Deserialize, Clone)]
pub struct LocalEpisode {
    #[serde(default)]
    pub session_group: Option<String>,
    pub formula_version: u16,
    pub started_at: LocalTime,
    pub ended_at: LocalTime,
    pub session: String,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub session_titles: Vec<String>,
    pub attempts: u32,
    #[serde(default)]
    pub pesdo_score_permille: Option<u16>,
    #[serde(default)]
    pub distinct_signatures: Vec<String>,
    #[serde(default)]
    pub files_touched: Vec<String>,
    pub human_edit_seconds: u64,
    pub agent_edit_seconds: u64,
    #[serde(default)]
    pub activity_seconds: std::collections::BTreeMap<String, u64>,
    pub resolved: bool,
    pub credited_seconds: u64,
    /// Event times and types. When present the server calculates the time and
    /// ignores the three totals above.
    #[serde(default)]
    pub credit_timeline: Option<Vec<hackai_scorer::CreditEvent>>,
    #[serde(default)]
    pub buckets: Vec<LocalBucket>,
    /// Per-turn, locally derived classifications. These values are tightly
    /// validated below so this field cannot become an alternate transcript
    /// upload channel.
    #[serde(default)]
    pub transcript_turns: Vec<LocalTranscriptTurn>,
}

#[derive(Deserialize, Clone)]
pub struct LocalTranscriptTurn {
    pub event_id: String,
    #[serde(deserialize_with = "compact_user_act")]
    pub user_act: String,
    pub act_confidence_permille: u16,
    #[serde(deserialize_with = "compact_new_information")]
    pub new_information: String,
    pub prompt_length_bucket: u8,
    pub fullcaps: bool,
    pub answers_question: bool,
    #[serde(deserialize_with = "compact_agent_state")]
    pub agent_state: String,
    #[serde(deserialize_with = "compact_verification")]
    pub verification: hackai_schema::VerificationState,
    pub files_changed_bucket: u8,
    pub tool_errors: u8,
    #[serde(default)]
    pub reason_codes: Vec<String>,
}

/// Transcript categories are small closed vocabularies. New clients send the
/// stable numeric code from `hackai_schema::transcript_code`; older queued
/// payloads still carry the snake_case label.
#[derive(Deserialize)]
#[serde(untagged)]
enum CompactLabel {
    Code(u8),
    Label(String),
}

impl CompactLabel {
    fn into_label<E: serde::de::Error>(
        self,
        decode: fn(u8) -> Option<&'static str>,
        field: &'static str,
    ) -> Result<String, E> {
        match self {
            Self::Label(label) => Ok(label),
            Self::Code(code) => decode(code)
                .map(str::to_owned)
                .ok_or_else(|| E::custom(format!("unknown {field} code {code}"))),
        }
    }
}

fn compact_user_act<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    CompactLabel::deserialize(deserializer)?
        .into_label(hackai_schema::transcript_code::decode_user_act, "user_act")
}

fn compact_new_information<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    CompactLabel::deserialize(deserializer)?.into_label(
        hackai_schema::transcript_code::decode_new_information,
        "new_information",
    )
}

fn compact_agent_state<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    CompactLabel::deserialize(deserializer)?.into_label(
        hackai_schema::transcript_code::decode_agent_state,
        "agent_state",
    )
}

fn compact_verification<'de, D>(
    deserializer: D,
) -> Result<hackai_schema::VerificationState, D::Error>
where
    D: Deserializer<'de>,
{
    let label = CompactLabel::deserialize(deserializer)?.into_label(
        hackai_schema::transcript_code::decode_verification,
        "verification",
    )?;
    hackai_schema::VerificationState::from_label(&label)
        .ok_or_else(|| serde::de::Error::custom(format!("unknown verification label {label}")))
}

#[derive(Deserialize, Clone)]
pub struct LocalTime(pub i64);

#[derive(Deserialize, Clone)]
pub struct LocalBucket {
    #[serde(default)]
    pub evidence_ids: Vec<LocalEventId>,
}

#[derive(Deserialize, Clone)]
pub struct LocalPromptEvent {
    #[serde(default = "unknown_harness")]
    pub harness: String,
    pub session_id: String,
    pub occurred_at_unix_ms: i64,
    #[serde(default)]
    pub pasted_environment_hint: bool,
    pub signals: serde_json::Value,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct LocalHarnessEvent {
    pub schema_version: u16,
    pub harness: String,
    pub event: String,
    pub session_id: String,
    pub occurred_at_unix_ms: i64,
    pub tool_category: String,
    pub outcome: String,
    #[serde(default)]
    pub prompt_id: Option<String>,
}

fn valid_harness_event(event: &LocalHarnessEvent) -> bool {
    let valid_source = if event.harness == "tmux" {
        matches!(event.event.as_str(), "focus-in" | "focus-out")
            && event.tool_category == "other"
            && event.outcome == "observed"
            && event.prompt_id.is_none()
    } else {
        matches!(
            event.harness.as_str(),
            "codex"
                | "claude-code"
                | "gemini"
                | "opencode"
                | "antigravity"
                | "aider"
                | "cursor"
                | "windsurf"
                | "copilot"
                | "cline"
                | "amp"
                | "acp"
        ) && matches!(
            event.event.as_str(),
            "post-tool"
                | "tool-failure"
                | "session-end"
                | "pre-invocation"
                | "before-agent"
                | "stop"
                | "tool-before"
                | "tool-after"
                | "permission"
                | "retry"
                | "user-prompt"
                | "prompt"
                | "post-write-code"
                | "subagent-stop"
                | "session-start"
                | "session-resume"
                | "turn-start"
                | "turn-end"
                | "interrupt"
                | "pre-tool"
        )
    };
    event.schema_version == 1
        && valid_source
        && safe_metadata(&event.session_id, 128)
        && (0..=253_402_300_799_999).contains(&event.occurred_at_unix_ms)
        && matches!(
            event.tool_category.as_str(),
            "test" | "lint" | "build" | "edit" | "read" | "subagent" | "other"
        )
        && matches!(event.outcome.as_str(), "error" | "observed")
        && event
            .prompt_id
            .as_deref()
            .is_none_or(|id| safe_metadata(id, 64))
}

fn should_store_harness_event(event: &LocalHarnessEvent) -> bool {
    // Session lifecycle markers are useful evidence even when they do not map
    // to a specific tool category. Keep them instead of silently acknowledging
    // and dropping them during sync.
    let lifecycle_event = matches!(
        event.event.as_str(),
        "session-start" | "session-resume" | "session-end" | "turn-end" | "interrupt"
    );
    lifecycle_event || event.tool_category != "other" || event.outcome == "error"
}

fn valid_prompt_event(event: &LocalPromptEvent) -> bool {
    safe_metadata(&event.harness, 64)
        && safe_metadata(&event.session_id, 128)
        && (0..=253_402_300_799_999).contains(&event.occurred_at_unix_ms)
        && event.signals.is_object()
        && serde_json::to_vec(&event.signals).is_ok_and(|signals| signals.len() <= 16 * 1024)
        && !contains_prompt_text(&event.signals)
}

fn valid_commit_claim(commit: &SyncCommitClaim) -> bool {
    valid_commit_hash(&commit.sha)
        && valid_commit_hash(&commit.tree_hash)
        && (0..=253_402_300_799_999).contains(&commit.committed_at_millis)
        && commit.files_changed <= 1_000_000
        && commit.lines_added <= 100_000_000
        && commit.lines_deleted <= 100_000_000
}

fn valid_prompt_metric(metric: &LocalPromptMetric) -> bool {
    (0..=253_402_300_799).contains(&metric.day_start_unix)
        && (1..=1_000_000).contains(&metric.prompt_count)
        && metric.proficiency_sum_permille >= 0
        && metric.slop_sum_permille >= 0
        && metric.proficiency_sum_permille <= metric.prompt_count * 1000
        && metric.slop_sum_permille <= metric.prompt_count * 1000
}

fn valid_user_feedback(feedback: &LocalUserFeedback) -> bool {
    if feedback
        .annotation_label
        .as_deref()
        .is_some_and(|label| !crate::annotations::VALID_LABELS.contains(&label))
    {
        return false;
    }
    if feedback.annotation_events.len() > 16
        || !feedback
            .annotation_events
            .iter()
            .all(|event| safe_metadata(event, 128))
    {
        return false;
    }
    let word_count = feedback.feedback.split_whitespace().count();
    (0..=253_402_300_799_999).contains(&feedback.recorded_at_unix_ms)
        && (1..=50).contains(&word_count)
        && feedback.feedback.len() <= 600
        && !feedback.feedback.chars().any(char::is_control)
}

fn valid_sync_records(req: &SyncRequest) -> bool {
    req.episodes.iter().all(valid_episode)
        && req.harness_events.iter().all(valid_harness_event)
        && req.prompt_events.iter().all(valid_prompt_event)
        && req.commits.len() <= 100
        && req.commits.iter().all(valid_commit_claim)
        && req
            .head_sha
            .as_deref()
            .is_none_or(|sha| sha.is_empty() || valid_commit_hash(sha))
        && req.annotations.iter().all(|annotation| {
            crate::annotations::VALID_LABELS.contains(&annotation.label.as_str())
                && safe_metadata(&annotation.session_key, 128)
                && safe_metadata(&annotation.evidence, 1_024)
                && !annotation.evidence.trim().is_empty()
        })
        && req.token_usage.iter().all(|usage| {
            usage.session_digest.len() == 64
                && usage
                    .session_digest
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
                && usage.input_tokens <= 1_000_000_000_000
                && usage.output_tokens <= 1_000_000_000_000
        })
        && req.prompt_metrics.iter().all(valid_prompt_metric)
        && req.user_feedback.iter().all(valid_user_feedback)
        && req
            .snapshot_at_ms
            .is_none_or(|timestamp| (1..=253_402_300_799_999).contains(&timestamp))
}

#[derive(Deserialize, Clone)]
pub struct LocalPromptMetric {
    pub day_start_unix: i64,
    pub prompt_count: i64,
    pub proficiency_sum_permille: i64,
    pub slop_sum_permille: i64,
}

#[derive(Deserialize, Clone)]
pub struct LocalUserFeedback {
    pub recorded_at_unix_ms: i64,
    pub feedback: String,
    pub annotation_label: Option<String>,
    #[serde(default)]
    pub annotation_events: Vec<String>,
}

fn unknown_harness() -> String {
    "unknown".to_owned()
}

fn unknown_environment_class() -> String {
    "unknown".to_owned()
}

fn valid_environment_class(value: &str) -> bool {
    matches!(
        value,
        "physical" | "vm" | "container" | "wsl" | "cloud_dev_env" | "unknown"
    )
}

fn safe_metadata(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && !value.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

fn contains_prompt_text(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => map.iter().any(|(key, value)| {
            matches!(key.as_str(), "prompt" | "prompt_text" | "content" | "text")
                || contains_prompt_text(value)
        }),
        serde_json::Value::Array(values) => values.iter().any(contains_prompt_text),
        _ => false,
    }
}

fn valid_transcript_turn(turn: &LocalTranscriptTurn) -> bool {
    matches!(
        turn.user_act.as_str(),
        "specify"
            | "nudge"
            | "report_failure"
            | "steer"
            | "decide"
            | "approve"
            | "reject_or_revert"
            | "interrupt"
            | "ask_to_understand"
            | "meta"
            | "prompt"
    ) && matches!(
        turn.new_information.as_str(),
        "low" | "medium" | "high" | "none"
    ) && matches!(
        turn.agent_state.as_str(),
        "asked"
            | "awaiting_response"
            | "planned"
            | "explained"
            | "edited_green"
            | "edited_red"
            | "edited_unverified"
            | "claimed_done_unverified"
            | "tool_error"
            | "blocked"
            | "looping"
    ) && turn.act_confidence_permille <= 1_000
        && safe_metadata(&turn.event_id, 256)
        && turn.reason_codes.len() <= 16
        && turn.reason_codes.iter().all(|code| {
            (1..=64).contains(&code.len())
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte == b'_')
        })
}

fn valid_harness(value: &str) -> bool {
    matches!(
        value,
        "Claude Code"
            | "Codex"
            | "OpenCode"
            | "Gemini"
            | "Gemini CLI"
            | "Aider"
            | "Qwen Code"
            | "Kimi Code"
            | "Zed"
            | "GitHub Copilot"
            | "Cline"
            | "Cursor"
            | "Antigravity"
            | "Windsurf"
            | "Amp"
            | "ACP"
            | "Your coding agent"
    )
}

fn valid_hardware_hashes(values: &std::collections::BTreeMap<String, String>) -> bool {
    values.len() <= 3
        && values.iter().all(|(kind, hash)| {
            matches!(kind.as_str(), "fingerprint" | "asset_tag" | "serial_number")
                && hash.len() == 64
                && hash
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        })
}

#[derive(Deserialize, Clone)]
pub struct LocalEventId(pub String);

#[derive(Serialize)]
pub struct SyncResponse {
    pub api_version: &'static str,
    pub status: &'static str,
    pub device_verified: bool,
    pub project_id: i64,
    pub user_id: i64,
    pub repository_id: Option<i64>,
    pub annotations_synced: i64,
    pub episodes_synced: i64,
    pub transcript_turns_synced: u64,
    pub prompt_events_synced: i64,
    pub harness_events_synced: i64,
    pub token_usage_synced: usize,
    pub prompt_metrics_synced: i64,
    pub user_feedback_synced: i64,
    pub hardware_review_required: bool,
    pub tampered_request: bool,
    pub github_url: Option<String>,
    pub commits_synced: usize,
    pub outcome_factor_permille: Option<i32>,
    pub github_gate_reason: Option<&'static str>,
}

#[derive(Serialize)]
pub struct BulkSyncResponse {
    pub api_version: &'static str,
    pub results: Vec<SyncResponse>,
}

#[track_caller]
fn sync_db_error(error: &sqlx::Error) -> StatusCode {
    let location = std::panic::Location::caller();
    let code = error.as_database_error().and_then(|error| error.code());
    eprintln!(
        "sync database failure at {}:{} (SQLSTATE {})",
        location.file(),
        location.line(),
        code.as_deref().unwrap_or("unavailable")
    );
    StatusCode::INTERNAL_SERVER_ERROR
}

pub fn routes() -> axum::Router<AppState> {
    // v2 is the canonical session-trace upload contract. v1 remains available
    // for installed CLIs and advertises deprecation headers until sunset.
    axum::Router::new()
        .route(hackai_schema::routes::UPLOAD, post(sync))
        .route(hackai_schema::routes::UPLOAD_BULK, post(sync_bulk))
        .route("/api/v1/upload", post(sync_legacy))
        .route("/api/v1/sync", post(sync_legacy))
}

fn json_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("application/json"))
}

async fn sync_bulk(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<BulkSyncResponse>, StatusCode> {
    if !json_content_type(&headers) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let req: BulkSyncRequest =
        serde_json::from_slice(&body).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    if req.batches.is_empty() || req.batches.len() > 20 {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    let digest = hex::encode(Sha256::digest(&body));
    let mut results = Vec::with_capacity(req.batches.len());
    for batch in req.batches {
        let Json(result) = sync_inner(
            state.clone(),
            headers.clone(),
            batch,
            Some(&digest),
            hackai_schema::routes::UPLOAD_BULK,
        )
        .await?;
        results.push(result);
    }
    Ok(Json(BulkSyncResponse {
        api_version: "v2",
        results,
    }))
}

async fn sync_legacy(
    State(state): State<AppState>,
    headers: HeaderMap,
    uri: Uri,
    body: Bytes,
) -> Result<Response, StatusCode> {
    if !json_content_type(&headers) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let req: SyncRequest =
        serde_json::from_slice(&body).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    let digest = hex::encode(Sha256::digest(&body));
    let mut response = sync_inner(state, headers, req, Some(&digest), uri.path())
        .await?
        .into_response();
    response
        .headers_mut()
        .insert("deprecation", HeaderValue::from_static("true"));
    response.headers_mut().insert(
        "warning",
        HeaderValue::from_static(
            "299 - \"HackAI API v1 upload will be sunset soon; migrate to /api/v2/upload\"",
        ),
    );
    response.headers_mut().insert(
        header::LINK,
        HeaderValue::from_static("</api/v2/upload>; rel=\"successor-version\""),
    );
    Ok(response)
}

async fn sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if !json_content_type(&headers) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let req: SyncRequest =
        serde_json::from_slice(&body).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    let digest = hex::encode(Sha256::digest(&body));
    let batch = req.batch_id.clone();
    let db = state.db.clone();
    let Json(result) = sync_inner(
        state,
        headers,
        req,
        Some(&digest),
        hackai_schema::routes::UPLOAD,
    )
    .await?;
    let mut response =
        serde_json::to_value(&result).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if result.device_verified {
        // `sync_inner` stores verified batches under this name.
        let stored_batch = format!("signed:{}", batch.as_deref().unwrap_or_default());
        let mut claims = serde_json::json!({
            "type": "hackai-upload-receipt-v1",
            "status": "received",
            "account_id": result.user_id.to_string(),
            "project_id": result.project_id.to_string(),
            "batch_id": batch,
            "body_sha256": digest,
            "received_at_unix_ms": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?.as_millis(),
        });
        // A retry of a committed batch signs the same stored proof.
        if let Some(credit) = crate::credit::claims(&db, result.user_id, &stored_batch)
            .await
            .map_err(|error| sync_db_error(&error))?
        {
            claims["credit"] = credit;
        }
        match sign_upload_receipt(claims).await {
            Ok(Some(receipt)) => {
                // Without it the sessions stay unsigned and the next sync retries.
                if let Err(error) =
                    crate::credit::save_receipt(&db, result.user_id, &stored_batch, &receipt).await
                {
                    let _ = sync_db_error(&error);
                }
                response["upload_receipt"] = receipt;
            }
            Ok(None) => {}
            Err(status) => {
                // The sync transaction has already committed. Return its
                // acknowledgement and make receipt state explicit so clients
                // can safely retain the same idempotent batch for retry.
                eprintln!(
                    "upload committed but receipt signing is unavailable (HTTP {})",
                    status.as_u16()
                );
                response["upload_receipt_status"] = serde_json::json!("pending");
                response["upload_receipt_error"] =
                    serde_json::json!("server receipt signer unavailable");
            }
        }
    }
    Ok(Json(response))
}

fn receipt_kms_env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn retryable_receipt_kms_response(status: reqwest::StatusCode, body_prefix: &[u8]) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || status.is_server_error()
        || (status == reqwest::StatusCode::FORBIDDEN
            && body_prefix
                .windows(b"error code: 1010".len())
                .any(|window| window == b"error code: 1010"))
}

async fn read_kms_error_prefix(response: &mut reqwest::Response) -> Vec<u8> {
    const MAX_ERROR_PREFIX: usize = 512;
    let mut prefix = Vec::with_capacity(MAX_ERROR_PREFIX);
    while prefix.len() < MAX_ERROR_PREFIX {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = MAX_ERROR_PREFIX - prefix.len();
                prefix.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            }
            Ok(None) | Err(_) => break,
        }
    }
    prefix
}

pub(crate) async fn sign_upload_receipt(
    claims: serde_json::Value,
) -> Result<Option<serde_json::Value>, StatusCode> {
    let Some(url) = receipt_kms_env("HACKAI_RECEIPT_KMS_URL") else {
        return if signed_uploads_required(
            std::env::var("HACKAI_REQUIRE_SIGNED_UPLOADS")
                .ok()
                .as_deref(),
        ) {
            Err(StatusCode::SERVICE_UNAVAILABLE)
        } else {
            Ok(None)
        };
    };
    let token =
        receipt_kms_env("HACKAI_RECEIPT_KMS_TOKEN").ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let key =
        receipt_kms_env("HACKAI_RECEIPT_KMS_KEY_ID").ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let mut endpoint = reqwest::Url::parse(&url).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if endpoint.scheme() != "https"
        || endpoint.host_str().is_none()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
        || uuid::Uuid::parse_str(&key).is_err()
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    endpoint
        .path_segments_mut()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .clear()
        .extend(["v1", "keys", &key, "sign"]);
    endpoint.set_query(None);
    endpoint.set_fragment(None);
    let message = STANDARD
        .encode(serde_json::to_vec(&claims).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(5))
        .user_agent(concat!("HackAI-Server/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let request_body = serde_json::json!({ "message_base64": message });
    let mut response = None;
    for attempt in 0..3 {
        let sent = client
            .post(endpoint.clone())
            .bearer_auth(&token)
            .header(reqwest::header::ACCEPT, "application/json")
            .json(&request_body)
            .send()
            .await;
        match sent {
            Ok(upstream) if upstream.status().is_success() => {
                response = Some(upstream);
                break;
            }
            Ok(mut upstream) => {
                let status = upstream.status();
                let cf_ray = upstream
                    .headers()
                    .get("cf-ray")
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("unavailable")
                    .to_owned();
                let prefix = read_kms_error_prefix(&mut upstream).await;
                if attempt < 2 && retryable_receipt_kms_response(status, &prefix) {
                    tokio::time::sleep(std::time::Duration::from_millis(150 * (attempt + 1))).await;
                    continue;
                }
                eprintln!("receipt KMS request failed (HTTP {status}, cf-ray {cf_ray})");
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            Err(error) => {
                if attempt < 2 {
                    tokio::time::sleep(std::time::Duration::from_millis(150 * (attempt + 1))).await;
                    continue;
                }
                eprintln!("receipt KMS request failed ({})", error.without_url());
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
        }
    }
    let response = response.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    const MAX_KMS_RESPONSE_BYTES: usize = 16_384;
    if response
        .content_length()
        .is_some_and(|length| length > MAX_KMS_RESPONSE_BYTES as u64)
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let mut response = response;
    let mut response_bytes = Vec::with_capacity(
        response
            .content_length()
            .unwrap_or(0)
            .min(MAX_KMS_RESPONSE_BYTES as u64) as usize,
    );
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    {
        if response_bytes.len().saturating_add(chunk.len()) > MAX_KMS_RESPONSE_BYTES {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        response_bytes.extend_from_slice(&chunk);
    }
    let signed: serde_json::Value = match serde_json::from_slice(&response_bytes) {
        Ok(signed) => signed,
        Err(error) => {
            eprintln!("receipt KMS returned invalid JSON ({error})");
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    match upload_receipt_from_kms(&signed, &key, &message) {
        Ok(receipt) => Ok(Some(receipt)),
        Err(status) => {
            let key_id_matches =
                signed.get("key_id").and_then(serde_json::Value::as_str) == Some(key.as_str());
            let signature_length = signed
                .get("signature_base64url")
                .and_then(serde_json::Value::as_str)
                .map_or(0, str::len);
            let has_version = signed
                .get("version")
                .and_then(serde_json::Value::as_u64)
                .is_some_and(|version| version > 0);
            eprintln!(
                "receipt KMS response rejected (key_id_matches={key_id_matches}, has_version={has_version}, signature_length={signature_length})"
            );
            Err(status)
        }
    }
}

fn upload_receipt_from_kms(
    signed: &serde_json::Value,
    key: &str,
    message: &str,
) -> Result<serde_json::Value, StatusCode> {
    if signed.get("key_id").and_then(serde_json::Value::as_str) != Some(key) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    let signature = signed
        .get("signature_base64url")
        .and_then(serde_json::Value::as_str)
        .filter(|value| {
            value.len() == 4412
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let version = signed
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .filter(|version| *version > 0)
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(serde_json::json!({
        "algorithm": "ML-DSA-65", "key_id": key, "key_version": version,
        "message_base64": message, "signature_base64url": signature,
    }))
}

pub(crate) async fn verify_upload_device(
    state: &AppState,
    headers: &HeaderMap,
    user_id: i64,
    digest: Option<&str>,
    batch: Option<&str>,
    endpoint: &str,
) -> Result<bool, StatusCode> {
    let required = signed_uploads_required(
        std::env::var("HACKAI_REQUIRE_SIGNED_UPLOADS")
            .ok()
            .as_deref(),
    );
    let Some(token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
    else {
        return if required {
            Err(StatusCode::UNAUTHORIZED)
        } else {
            Ok(false)
        };
    };
    let token_hash = Sha256::digest(token.as_bytes());
    let keys = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT public_key FROM api_key_upload_keys WHERE token_hash = $1 \
         UNION SELECT upload_public_key FROM api_keys WHERE user_id = $2 AND token_hash = $1 \
           AND revoked_at IS NULL AND upload_public_key IS NOT NULL",
    )
    .bind(token_hash.as_slice())
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| sync_db_error(&error))?;
    if keys.is_empty() {
        return if required {
            Err(StatusCode::UNAUTHORIZED)
        } else {
            Ok(false)
        };
    }
    let digest = digest.ok_or(StatusCode::UNAUTHORIZED)?;
    let signature = headers
        .get("x-hackai-upload-signature")
        .and_then(|v| v.to_str().ok())
        .filter(|value| value.len() == 4412)
        .and_then(|value| STANDARD.decode(value).ok())
        .filter(|value| value.len() == 3309)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let message = device_signature_message(&token_hash, endpoint, digest);
    if !upload_signature_matches(&keys, message.as_bytes(), &signature) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let batch = batch
        .filter(|value| safe_metadata(value, 128))
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let claim = sqlx::query_scalar::<_, String>(
        "INSERT INTO upload_claims (user_id, batch_id, body_sha256) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, batch_id) DO UPDATE SET body_sha256 = upload_claims.body_sha256
         WHERE upload_claims.body_sha256 = EXCLUDED.body_sha256 RETURNING body_sha256",
    )
    .bind(user_id)
    .bind(batch)
    .bind(digest)
    .fetch_optional(&state.db)
    .await
    .map_err(|error| sync_db_error(&error))?;
    claim.map(|_| true).ok_or(StatusCode::CONFLICT)
}

fn upload_signature_matches(keys: &[Vec<u8>], message: &[u8], signature: &[u8]) -> bool {
    keys.iter().any(|key| {
        aws_lc_rs::signature::UnparsedPublicKey::new(&aws_lc_rs::signature::ML_DSA_65, key)
            .verify(message, signature)
            .is_ok()
    })
}

fn signed_uploads_required(setting: Option<&str>) -> bool {
    setting != Some("0")
}

fn device_signature_message(token_hash: &[u8], endpoint: &str, body_hash: &str) -> String {
    format!(
        "hackai-upload-v3\nPOST\n{endpoint}\n{}\n{body_hash}",
        hex::encode(token_hash)
    )
}

async fn sync_inner(
    state: AppState,
    headers: HeaderMap,
    mut req: SyncRequest,
    digest: Option<&str>,
    endpoint: &str,
) -> Result<Json<SyncResponse>, StatusCode> {
    // Validate the complete request before writing anything. This keeps an
    // invalid child record from being silently skipped while the CLI advances
    // its event cursors or records the batch as complete.
    if !valid_sync_records(&req) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // Server-derived only: an upload is kept but visibly marked when the
    // source-of-truth SKILL.md hash differs from deployed policy.
    let trusted_release =
        sqlx::query("SELECT 1 FROM trusted_cli_releases WHERE sha256 = $1 AND active = TRUE")
            .bind(&req.cli_release_sha256)
            .fetch_optional(&state.db)
            .await
            .map_err(|error| sync_db_error(&error))?
            .is_some();
    let adapter_hashes_valid = req
        .adapter_sha256
        .values()
        .all(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let tampered_request = req.annotation_policy_sha256 != annotation_policy_sha256()
        || !trusted_release
        || !adapter_hashes_valid;

    // Find or create the user
    let user_row = sqlx::query("SELECT id FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|error| sync_db_error(&error))?
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let user_id: i64 = user_row
        .try_get("id")
        .map_err(|error| sync_db_error(&error))?;

    let upload_claim_id = req.batch_id.as_deref().map(|id| format!("sync:{id}"));
    let device_verified = verify_upload_device(
        &state,
        &headers,
        user_id,
        digest,
        upload_claim_id.as_deref(),
        endpoint,
    )
    .await?;
    if device_verified {
        req.batch_id = req.batch_id.map(|id| format!("signed:{id}"));
    }

    if !valid_hardware_hashes(&req.hardware_hashes)
        || !valid_environment_class(&req.environment_class)
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let presented_hashes: Vec<&str> = req.hardware_hashes.values().map(String::as_str).collect();
    let presented_banned_hashes: Vec<String> = sqlx::query_scalar(
        "SELECT rtrim(sha256_hash)::text FROM hardware_bans WHERE sha256_hash = ANY($1::bpchar[])",
    )
    .bind(&presented_hashes)
    .fetch_all(&state.db)
    .await
    .map_err(|error| sync_db_error(&error))?;
    // Keep account-level review signals sticky across collector changes or
    // clients that stop reporting a previously seen identifier. A new
    // fingerprint must not hide another banned hash already linked to the
    // account; this flags review but never rejects the sync.
    let linked_banned_hashes: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT rtrim(f.sha256_hash)::text FROM hardware_fingerprints f \
         JOIN hardware_bans b USING (sha256_hash) WHERE f.user_id = $1",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|error| sync_db_error(&error))?;
    let hardware_review_hashes =
        merge_hardware_review_hashes(presented_banned_hashes, linked_banned_hashes);
    let hardware_review_required = !hardware_review_hashes.is_empty();
    for (kind, hash) in &req.hardware_hashes {
        sqlx::query(
            "INSERT INTO hardware_fingerprints (user_id, kind, sha256_hash, environment_class) VALUES ($1, $2, $3, $4) \
             ON CONFLICT (user_id, kind, sha256_hash) DO UPDATE SET last_seen_at = now(), environment_class = EXCLUDED.environment_class",
        )
        .bind(user_id)
        .bind(kind)
        .bind(hash)
        .bind(&req.environment_class)
        .execute(&state.db)
        .await
        .map_err(|error| sync_db_error(&error))?;
        if req.environment_class == "physical" {
            if hardware_review_hashes.iter().any(|banned| banned == hash) {
                continue;
            }
            let linked_users = sqlx::query_scalar::<_, i64>("SELECT user_id FROM hardware_fingerprints WHERE sha256_hash = $1 AND user_id <> $2")
                .bind(hash)
                .bind(user_id)
                .fetch_all(&state.db)
                .await
                .map_err(|error| sync_db_error(&error))?;
            for related_user_id in linked_users {
                let cluster_key = format!("hardware:{hash}");
                let cluster_id: i64 = sqlx::query_scalar("INSERT INTO review_clusters (cluster_key) VALUES ($1) ON CONFLICT (cluster_key) DO UPDATE SET updated_at = now() RETURNING id")
                    .bind(&cluster_key).fetch_one(&state.db).await.map_err(|error| sync_db_error(&error))?;
                let dedupe_key = format!("hardware-link:{user_id}:{hash}");
                let case_id: i64 = sqlx::query_scalar("INSERT INTO review_cases (cluster_id, subject_user_id, dedupe_key, priority, summary) VALUES ($1, $2, $3, 0, 'Shared physical-device hash requires review') ON CONFLICT (dedupe_key) DO UPDATE SET updated_at = now() RETURNING id")
                    .bind(cluster_id).bind(user_id).bind(&dedupe_key).fetch_one(&state.db).await.map_err(|error| sync_db_error(&error))?;
                let _ = sqlx::query("INSERT INTO review_case_edges (case_id, edge_type, strength, subject_value, related_user_id) VALUES ($1, 'shared_device_hash', 'strong', $2, $3) ON CONFLICT DO NOTHING")
                    .bind(case_id).bind(hash).bind(related_user_id).execute(&state.db).await;
            }
        }
    }

    // Parse GitHub URL from remote
    let github_url = req.remote_url.as_deref().and_then(parse_github_url);
    let (remote_owner, remote_name) = github_url
        .as_ref()
        .map(|(o, n)| (o.as_str(), n.as_str()))
        .unzip();

    // Find or create project
    let local_project_name = req
        .project_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.len() <= 120 && !name.contains(['/', '\\']))
        .unwrap_or("local-project");
    let project_name = remote_name.unwrap_or(local_project_name);
    let project_id = resolve_project(
        &state.db,
        user_id,
        project_name,
        newest_activity_ms(&req.episodes, &req.prompt_events),
    )
    .await
    .map_err(|error| sync_db_error(&error))?;

    if tampered_request {
        let _ = sqlx::query(
            "INSERT INTO tampered_sync_requests (user_id, project_id, observed_policy_sha256) VALUES ($1, $2, $3)",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(&req.annotation_policy_sha256)
        .execute(&state.db)
        .await;
    }

    // Find or create repository record
    let repository_id = if let (Some(owner), Some(name)) = (remote_owner, remote_name) {
        let repo_row = sqlx::query(
            "INSERT INTO repositories (project_id, remote_owner, remote_name, public, remote_url, head_sha) \
             VALUES ($1, $2, $3, false, $4, $5) \
             ON CONFLICT (project_id) DO UPDATE SET \
               remote_owner = EXCLUDED.remote_owner, \
               remote_name = EXCLUDED.remote_name, \
               remote_url = EXCLUDED.remote_url, \
               head_sha = EXCLUDED.head_sha \
             RETURNING id",
        )
        .bind(project_id)
        .bind(owner)
        .bind(name)
        .bind(req.remote_url.as_deref())
        .bind(req.head_sha.as_deref())
        .fetch_one(&state.db)
        .await
        .map_err(|error| sync_db_error(&error))?;
        Some(
            repo_row
                .try_get::<i64, _>("id")
                .map_err(|error| sync_db_error(&error))?,
        )
    } else {
        None
    };

    // Device bans create an admin-review signal, not a sync rejection. Store
    // the flag independently so idempotent retries still surface it.
    record_hardware_review_flags(&state.db, user_id, &hardware_review_hashes).await?;

    // Idempotent on batch hash: a batch already applied for this user is skipped
    // wholesale so retries never duplicate episodes or double-count credit.
    // Fast-path SELECT avoids the GitHub gate on retries; the batch is marked
    // atomically inside the write transaction below (race-safe).
    if let Some(batch_id) = &req.batch_id {
        let already: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM processed_batches WHERE user_id = $1 AND batch_id = $2)",
        )
        .bind(user_id)
        .bind(batch_id)
        .fetch_one(&state.db)
        .await
        .map_err(|error| sync_db_error(&error))?;
        if already {
            return Ok(Json(SyncResponse {
                api_version: "v2",
                status: "synced",
                device_verified,
                project_id,
                user_id,
                repository_id,
                annotations_synced: 0,
                episodes_synced: 0,
                transcript_turns_synced: 0,
                prompt_events_synced: 0,
                harness_events_synced: 0,
                token_usage_synced: 0,
                prompt_metrics_synced: 0,
                user_feedback_synced: 0,
                hardware_review_required,
                tampered_request,
                github_url: github_url.map(|(o, n)| format!("https://github.com/{}/{}", o, n)),
                commits_synced: 0,
                outcome_factor_permille: None,
                github_gate_reason: None,
            }));
        }
    }

    let mut gate = match (
        github_url.as_ref(),
        req.head_sha.as_deref().filter(|sha| !sha.is_empty()),
    ) {
        (Some((owner, name)), Some(sha)) => github_submission_gate(owner, name, sha).await,
        (Some(_), None) => GateDecision {
            outcome_factor_permille: 0,
            reason: "missing_head",
            repository_public: None,
            github_observed: false,
        },
        (None, _) => GateDecision {
            outcome_factor_permille: 0,
            reason: "not_github_origin",
            repository_public: None,
            github_observed: false,
        },
    };

    // A tampered client forfeits all outcome credit regardless of the GitHub gate.
    if tampered_request {
        gate.outcome_factor_permille = 0;
        gate.reason = "tampered_client";
    }

    // All writes from batch marking onward run in one transaction so a
    // mid-sync DB failure rolls back cleanly and can be retried without data
    // loss. The GitHub gate (external HTTP) deliberately stays outside it.
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|error| sync_db_error(&error))?;

    if let Some(batch_id) = &req.batch_id {
        let marked = sqlx::query(
            "INSERT INTO processed_batches (user_id, batch_id) VALUES ($1, $2) ON CONFLICT (user_id, batch_id) DO NOTHING RETURNING id",
        )
        .bind(user_id)
        .bind(batch_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        if marked.is_none() {
            // A concurrent sync already marked this batch; roll back and report synced.
            return Ok(Json(SyncResponse {
                api_version: "v2",
                status: "synced",
                device_verified,
                project_id,
                user_id,
                repository_id,
                annotations_synced: 0,
                episodes_synced: 0,
                transcript_turns_synced: 0,
                prompt_events_synced: 0,
                harness_events_synced: 0,
                token_usage_synced: 0,
                prompt_metrics_synced: 0,
                user_feedback_synced: 0,
                hardware_review_required,
                tampered_request,
                github_url: github_url.map(|(o, n)| format!("https://github.com/{}/{}", o, n)),
                commits_synced: 0,
                outcome_factor_permille: None,
                github_gate_reason: None,
            }));
        }
    }

    if let (Some(repo_id), Some(public)) = (repository_id, gate.repository_public) {
        sqlx::query("UPDATE repositories SET public = $1 WHERE id = $2")
            .bind(public)
            .bind(repo_id)
            .execute(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
    }

    let mut commits_synced = 0;
    if let Some(repo_id) = repository_id {
        for commit in &req.commits {
            sqlx::query(
                "INSERT INTO commits (sha, repository_id, user_id, tree_hash, committed_at, files_changed, lines_added, lines_deleted) \
                 VALUES ($1, $2, $3, $4, to_timestamp($5::double precision / 1000), $6, $7, $8) \
                 ON CONFLICT (sha) DO NOTHING",
            )
            .bind(&commit.sha)
            .bind(repo_id)
            .bind(user_id)
            .bind(&commit.tree_hash)
            .bind(commit.committed_at_millis as f64)
            .bind(i64::from(commit.files_changed))
            .bind(i64::from(commit.lines_added))
            .bind(i64::from(commit.lines_deleted))
            .execute(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
            commits_synced += 1;
        }
    }

    // A globally reused SHA never transfers verification or ownership between users.
    let head_tree = req
        .commits
        .iter()
        .find(|commit| Some(commit.sha.as_str()) == req.head_sha.as_deref())
        .map(|commit| commit.tree_hash.clone())
        .unwrap_or_else(|| "0000000000000000000000000000000000000000".to_owned());
    if let (Some(sha), Some(repo_id)) = (&req.head_sha, repository_id)
        && !sha.is_empty()
    {
        sqlx::query(
            "INSERT INTO commits (sha, repository_id, user_id, tree_hash) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (sha) DO NOTHING",
        )
        .bind(sha)
        .bind(repo_id)
        .bind(user_id)
        .bind(&head_tree)
        .execute(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        let owned = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM commits WHERE sha = $1 AND repository_id = $2 AND user_id = $3)",
        )
        .bind(sha)
        .bind(repo_id)
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        if !owned {
            gate.outcome_factor_permille = 0;
            gate.reason = "commit_claim_conflict";
            gate.github_observed = false;
        } else {
            sqlx::query(
                "INSERT INTO submissions (user_id, project_id, commit_sha, tree_hash, outcome_factor_permille, github_gate_reason, github_observed_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $7 THEN now() ELSE NULL END) \
                 ON CONFLICT (user_id, project_id, commit_sha, tree_hash) DO UPDATE SET \
                 outcome_factor_permille = EXCLUDED.outcome_factor_permille, \
                 github_gate_reason = EXCLUDED.github_gate_reason, \
                 github_observed_at = EXCLUDED.github_observed_at",
            )
            .bind(user_id)
            .bind(project_id)
            .bind(sha)
            .bind(&head_tree)
            .bind(gate.outcome_factor_permille)
            .bind(gate.reason)
            .bind(gate.github_observed)
            .execute(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
            if gate.github_observed {
                sqlx::query("UPDATE commits SET github_observed_at = now() WHERE sha = $1")
                    .bind(sha)
                    .execute(&mut *tx)
                    .await
                    .map_err(|error| sync_db_error(&error))?;
            }
        }
    }

    // Sync annotations
    let mut annotations_synced: i64 = 0;
    for ann in &req.annotations {
        let result = sqlx::query(
            "INSERT INTO annotations (user_id, project_id, session_key, label, evidence, applied, discount_permille) \
             VALUES ($1, $2, $3, $4, $5, $6, $7) \
             ON CONFLICT (user_id, (COALESCE(project_id, 0)), session_key, label, evidence) \
             WHERE octet_length(session_key) <= 128 AND octet_length(evidence) <= 1_024 \
             DO NOTHING",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(&ann.session_key)
        .bind(&ann.label)
        .bind(&ann.evidence)
        .bind(false)    // annotations begin unapplied
        .bind(0)        // only server policy may apply discounts
        .execute(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        annotations_synced += i64::from(result.rows_affected() > 0);
    }

    let snapshot_at_ms = req
        .snapshot_at_ms
        .filter(|timestamp| *timestamp > 0)
        .map(|timestamp| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| {
                    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
                });
            timestamp.min(now)
        });
    let mut episodes_synced: i64 = 0;
    let mut transcript_turns_synced = 0_u64;
    let received_at_ms = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .as_millis(),
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let timelines_required = crate::credit::timelines_required();
    let mut stored_episodes = Vec::with_capacity(req.episodes.len());
    crate::hackatime::lock(&mut tx, user_id)
        .await
        .map_err(|error| sync_db_error(&error))?;
    for episode in &req.episodes {
        let time = crate::credit::calculate(
            episode.credit_timeline.as_deref(),
            crate::credit::Seconds {
                human: episode.human_edit_seconds,
                agent: episode.agent_edit_seconds,
                credited: episode.credited_seconds,
            },
            episode.ended_at.0,
            received_at_ms,
            timelines_required,
        );
        let started_seconds = episode.started_at.0 / 1_000;
        let ended_seconds = episode.ended_at.0 / 1_000;
        let evidence: Vec<String> = episode
            .buckets
            .iter()
            .flat_map(|bucket| bucket.evidence_ids.iter())
            .map(|id| id.0.clone())
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .collect();
        // Sanitize raw file paths: store only HMAC-SHA256 digests keyed by a
        // server secret, so no raw paths are ever persisted (admin sees
        // count/hash only because raw paths are no longer stored).
        let sanitized_files: Vec<String> = episode
            .files_touched
            .iter()
            .map(|path| hex::encode(hmac_sha256(files_hmac_secret(&state), path.as_bytes())))
            .collect();
        let episode_id: Option<i64> = sqlx::query_scalar(
            "INSERT INTO productive_episodes \
             (user_id, project_id, session_key, harness, started_at, ended_at, attempts, signatures, files_touched, \
              human_edit_seconds, agent_edit_seconds, resolved, credited_seconds, evidence_ids, formula_version, batch_id, outcome_factor_permille, pesdo_score_permille, activity_seconds, snapshot_at_ms, session_titles, pre_init_review_status, pre_init_candidate_credit_seconds, session_group, credit_source, credit_timeline) \
             VALUES ($1, $2, $3, $4, to_timestamp($5), to_timestamp($6), $7, $8, $9, $10, $11, $12, \
               CASE WHEN to_timestamp($5) < (SELECT tracking_initialized_at FROM projects WHERE id = $2) AND $13 > 0 THEN 0 ELSE $13 END, \
               $14, $15, $16, $17, $18, $19, $20, $21, \
               CASE WHEN to_timestamp($5) < (SELECT tracking_initialized_at FROM projects WHERE id = $2) AND $13 > 0 THEN 'pending' ELSE 'not_applicable' END, $13, $22, $23, $24) \
             ON CONFLICT (user_id, project_id, session_key, started_at) DO UPDATE SET \
               harness = EXCLUDED.harness, ended_at = EXCLUDED.ended_at, attempts = EXCLUDED.attempts, signatures = EXCLUDED.signatures, \
               files_touched = EXCLUDED.files_touched, human_edit_seconds = EXCLUDED.human_edit_seconds, \
               agent_edit_seconds = EXCLUDED.agent_edit_seconds, resolved = EXCLUDED.resolved, \
               credited_seconds = CASE WHEN productive_episodes.pre_init_review_status = 'approved' THEN LEAST(EXCLUDED.pre_init_candidate_credit_seconds, EXCLUDED.human_edit_seconds) WHEN productive_episodes.pre_init_review_status IN ('pending', 'rejected') THEN 0 ELSE EXCLUDED.credited_seconds END, \
               pre_init_review_status = CASE WHEN productive_episodes.pre_init_review_status IN ('approved', 'rejected') THEN productive_episodes.pre_init_review_status ELSE EXCLUDED.pre_init_review_status END, \
               pre_init_candidate_credit_seconds = EXCLUDED.pre_init_candidate_credit_seconds, evidence_ids = EXCLUDED.evidence_ids, \
               formula_version = EXCLUDED.formula_version, outcome_factor_permille = EXCLUDED.outcome_factor_permille, \
               pesdo_score_permille = EXCLUDED.pesdo_score_permille, activity_seconds = COALESCE(EXCLUDED.activity_seconds, productive_episodes.activity_seconds), \
               snapshot_at_ms = EXCLUDED.snapshot_at_ms, batch_id = EXCLUDED.batch_id, session_titles = EXCLUDED.session_titles, session_group = COALESCE(EXCLUDED.session_group, productive_episodes.session_group), \
               credit_source = EXCLUDED.credit_source, credit_timeline = EXCLUDED.credit_timeline \
             WHERE (EXCLUDED.snapshot_at_ms IS NOT NULL AND \
                 (productive_episodes.snapshot_at_ms IS NULL OR EXCLUDED.snapshot_at_ms > productive_episodes.snapshot_at_ms)) \
               OR (productive_episodes.session_group IS NULL AND EXCLUDED.session_group IS NOT NULL AND EXCLUDED.snapshot_at_ms = productive_episodes.snapshot_at_ms) \
               OR (EXCLUDED.snapshot_at_ms IS NULL AND productive_episodes.snapshot_at_ms IS NULL \
                   AND EXCLUDED.ended_at > productive_episodes.ended_at) \
             RETURNING id",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(&episode.session)
        .bind(episode.harness.as_deref())
        .bind(started_seconds as f64)
        .bind(ended_seconds as f64)
        .bind(i64::from(episode.attempts))
        .bind(serde_json::json!(episode.distinct_signatures))
        .bind(serde_json::json!(sanitized_files))
        .bind(i64::try_from(time.human).ok().unwrap_or(0))
        .bind(i64::try_from(time.agent).ok().unwrap_or(0))
        .bind(episode.resolved)
        .bind(i64::try_from(time.credited.min(time.human)).ok().unwrap_or(0))
        .bind(serde_json::json!(evidence))
        .bind(i32::from(episode.formula_version))
        .bind(req.batch_id.as_deref())
        .bind(gate.outcome_factor_permille)
        .bind(episode.pesdo_score_permille.map(i32::from))
        .bind((!episode.activity_seconds.is_empty()).then(|| serde_json::json!(episode.activity_seconds)))
        .bind(snapshot_at_ms)
        .bind(&episode.session_titles)
        .bind(episode.session_group.as_deref().filter(|value| safe_metadata(value, 128)))
        .bind(if episode.credit_timeline.is_some() { "server" } else { "client" })
        .bind(episode.credit_timeline.as_ref().map(sqlx::types::Json))
        .fetch_optional(&mut *tx)
        .await
        .map_err(|error| {
            eprintln!("episode sync insert failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

        let Some(episode_id) = episode_id else {
            continue;
        };

        // One session can arrive as different blocks: a history import moves the
        // start, and Codex is seen by hooks and by import. Only the newest
        // snapshot of the same time counts. This is limited to harnesses with
        // unique session IDs, because Git events share one group in every
        // checkout.
        let stale: Vec<i64> = sqlx::query_scalar(
            "SELECT CASE WHEN other.snapshot_at_ms > new.snapshot_at_ms THEN new.id ELSE other.id END \
             FROM productive_episodes new JOIN productive_episodes other \
               ON other.user_id = new.user_id AND other.project_id = new.project_id \
               AND other.session_group = new.session_group AND other.id <> new.id \
               AND other.snapshot_at_ms <> new.snapshot_at_ms \
               AND other.started_at <= new.ended_at AND other.ended_at >= new.started_at \
             WHERE new.id = $1 AND new.harness IN ('Codex', 'Claude Code')",
        )
        .bind(episode_id)
        .fetch_all(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        drop_superseded_episodes(&mut tx, &stale).await?;
        if stale.contains(&episode_id) {
            // Nothing newer to store for this block.
            continue;
        }
        // CLIs up to 0.4.10 imported Aider's own output as prompts with invented
        // times. Those imports always used these two groups.
        if episode.harness.as_deref() == Some("Aider") {
            let legacy: Vec<i64> = sqlx::query_scalar(
                "SELECT id FROM productive_episodes \
                 WHERE user_id = $1 AND project_id = $2 AND session_group = ANY($3) \
                   AND snapshot_at_ms < $4",
            )
            .bind(user_id)
            .bind(project_id)
            .bind([".aider.chat.history", ".aider.input"].map(legacy_aider_group))
            .bind(snapshot_at_ms)
            .fetch_all(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
            drop_superseded_episodes(&mut tx, &legacy).await?;
        }

        let pre_init_pending: bool = sqlx::query_scalar(
            "SELECT pre_init_review_status = 'pending' FROM productive_episodes WHERE id = $1",
        )
        .bind(episode_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        if pre_init_pending {
            let cluster_id: i64 = sqlx::query_scalar(
                "INSERT INTO review_clusters (cluster_key) VALUES ($1) ON CONFLICT (cluster_key) DO UPDATE SET updated_at = now() RETURNING id",
            )
            .bind(format!("pre-init:{user_id}:{project_id}"))
            .fetch_one(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
            sqlx::query(
                "INSERT INTO review_cases (cluster_id, subject_user_id, dedupe_key, priority, summary) \
                 VALUES ($1, $2, $3, 100, 'Pre-initialization session time awaits admin approval') \
                 ON CONFLICT (dedupe_key) DO UPDATE SET updated_at = now()",
            )
            .bind(cluster_id)
            .bind(user_id)
            .bind(format!("pre-init-episode:{episode_id}"))
            .execute(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
        }

        // Replace this episode's derived trace as a unit. The parent upsert
        // makes retries idempotent; deleting dependent rows prevents stale
        // classifications after the local processor is rerun.
        if snapshot_at_ms.is_some() || !episode.transcript_turns.is_empty() {
            sqlx::query("DELETE FROM derived_session_transcript_turns WHERE episode_id = $1")
                .bind(episode_id)
                .execute(&mut *tx)
                .await
                .map_err(|error| sync_db_error(&error))?;
        }
        for (turn_index, turn) in episode.transcript_turns.iter().enumerate() {
            let user_act = hackai_schema::transcript_code::encode_user_act(&turn.user_act)
                .ok_or(StatusCode::BAD_REQUEST)?;
            let new_information =
                hackai_schema::transcript_code::encode_new_information(&turn.new_information)
                    .ok_or(StatusCode::BAD_REQUEST)?;
            let agent_state = hackai_schema::transcript_code::encode_agent_state(&turn.agent_state)
                .ok_or(StatusCode::BAD_REQUEST)?;
            let verification =
                hackai_schema::transcript_code::encode_verification(turn.verification.as_str())
                    .ok_or(StatusCode::BAD_REQUEST)?;
            sqlx::query(
                "INSERT INTO derived_session_transcript_turns \
                 (episode_id, turn_index, event_id, user_act, act_confidence_permille, \
                  new_information, prompt_length_bucket, fullcaps, answers_question, \
                  agent_state, verification, files_changed_bucket, tool_errors, reason_codes) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
            )
            .bind(episode_id)
            .bind(i32::try_from(turn_index).map_err(|_| StatusCode::BAD_REQUEST)?)
            .bind(&turn.event_id)
            .bind(i16::from(user_act))
            .bind(i32::from(turn.act_confidence_permille))
            .bind(i16::from(new_information))
            .bind(i16::from(turn.prompt_length_bucket))
            .bind(turn.fullcaps)
            .bind(turn.answers_question)
            .bind(i16::from(agent_state))
            .bind(i16::from(verification))
            .bind(i16::from(turn.files_changed_bucket))
            .bind(i16::from(turn.tool_errors))
            .bind(serde_json::json!(turn.reason_codes))
            .execute(&mut *tx)
            .await
            .map_err(|error| sync_db_error(&error))?;
        }
        stored_episodes.push(episode_id);
        episodes_synced += 1;
        transcript_turns_synced += episode.transcript_turns.len() as u64;
    }

    // May also change sessions from earlier uploads, which then need a new proof.
    stored_episodes.extend(
        crate::credit::remove_overlap(&mut tx, user_id)
            .await
            .map_err(|error| sync_db_error(&error))?,
    );
    if let Some(batch_id) = &req.batch_id {
        crate::credit::record_proof(&mut tx, user_id, batch_id, &stored_episodes)
            .await
            .map_err(|error| sync_db_error(&error))?;
    }

    crate::hackatime::recalculate(&mut tx, user_id)
        .await
        .map_err(|error| sync_db_error(&error))?;

    let mut harness_events_synced = 0;
    for event in &req.harness_events {
        if !should_store_harness_event(event) {
            continue;
        }
        let result = sqlx::query("INSERT INTO harness_events (user_id, project_id, harness, session_id, event, occurred_at, tool_category, outcome, prompt_id) VALUES ($1, $2, $3, $4, $5, to_timestamp($6::double precision / 1000), $7, $8, $9) ON CONFLICT DO NOTHING")
            .bind(user_id).bind(project_id).bind(&event.harness).bind(&event.session_id)
            .bind(&event.event).bind(event.occurred_at_unix_ms).bind(&event.tool_category).bind(&event.outcome)
            .bind(&event.prompt_id)
            .execute(&mut *tx).await.map_err(|error| sync_db_error(&error))?;
        harness_events_synced += i64::from(result.rows_affected() > 0);
    }
    let mut prompt_events_synced = 0;
    for event in &req.prompt_events {
        sqlx::query("INSERT INTO prompt_events (user_id, project_id, harness, session_id, occurred_at, pasted_environment_hint, tampered_request, signals) VALUES ($1, $2, $3, $4, to_timestamp($5::double precision / 1000), $6, $7, $8) ON CONFLICT (user_id, project_id, session_id, occurred_at) DO UPDATE SET harness = EXCLUDED.harness, pasted_environment_hint = EXCLUDED.pasted_environment_hint, tampered_request = EXCLUDED.tampered_request, signals = EXCLUDED.signals")
            .bind(user_id).bind(project_id).bind(&event.harness).bind(&event.session_id).bind(event.occurred_at_unix_ms).bind(event.pasted_environment_hint).bind(tampered_request).bind(&event.signals).execute(&mut *tx).await.map_err(|error| sync_db_error(&error))?;
        prompt_events_synced += 1;
    }

    let mut prompt_metrics_synced = 0;
    for usage in &req.token_usage {
        sqlx::query(
            "INSERT INTO session_token_usage (user_id, project_id, session_digest, input_tokens, output_tokens)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (user_id, project_id, session_digest) DO UPDATE SET
             input_tokens = GREATEST(session_token_usage.input_tokens, EXCLUDED.input_tokens),
             output_tokens = GREATEST(session_token_usage.output_tokens, EXCLUDED.output_tokens)",
        ).bind(user_id).bind(project_id).bind(&usage.session_digest)
            .bind(usage.input_tokens as i64).bind(usage.output_tokens as i64)
            .execute(&mut *tx).await.map_err(|error| sync_db_error(&error))?;
    }

    for metric in &req.prompt_metrics {
        sqlx::query(
            "INSERT INTO prompt_metrics (user_id, project_id, day_start, prompt_count, proficiency_sum_permille, slop_sum_permille) VALUES ($1, $2, to_timestamp($3), $4, $5, $6) ON CONFLICT (user_id, project_id, day_start) DO UPDATE SET prompt_count = EXCLUDED.prompt_count, proficiency_sum_permille = EXCLUDED.proficiency_sum_permille, slop_sum_permille = EXCLUDED.slop_sum_permille",
        )
        .bind(user_id).bind(project_id).bind(metric.day_start_unix)
        .bind(metric.prompt_count).bind(metric.proficiency_sum_permille).bind(metric.slop_sum_permille)
        .execute(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        prompt_metrics_synced += 1;
    }

    let mut user_feedback_synced = 0;
    for feedback in &req.user_feedback {
        let result = sqlx::query(
            "INSERT INTO user_feedback (user_id, project_id, recorded_at, feedback, annotation_label, annotation_events) \
             VALUES ($1, $2, to_timestamp($3::double precision / 1000), $4, $5, $6) \
             ON CONFLICT (user_id, project_id, recorded_at) DO NOTHING",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(feedback.recorded_at_unix_ms)
        .bind(&feedback.feedback)
        .bind(&feedback.annotation_label)
        .bind(&feedback.annotation_events)
        .execute(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        user_feedback_synced += i64::from(result.rows_affected() > 0);
    }

    tx.commit().await.map_err(|error| sync_db_error(&error))?;

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as i64)
        .unwrap_or_default();
    crate::hackatime::refresh_soon(&state.db, project_id);
    crate::risk::flag_soon(&state.db, user_id);
    let latest_active_session_start = req
        .episodes
        .iter()
        .filter(|episode| {
            episode.ended_at.0 <= now_ms.saturating_add(60_000)
                && now_ms.saturating_sub(episode.ended_at.0) <= 15 * 60 * 1000
        })
        .max_by_key(|episode| episode.ended_at.0)
        .map(|episode| episode.started_at.0);
    if let Some(started_at_ms) = latest_active_session_start {
        let slack_state = state.clone();
        tokio::spawn(async move {
            crate::slack_status::update_after_sync(
                &slack_state,
                user_id,
                project_id,
                started_at_ms,
            )
            .await;
        });
    }

    state
        .sse_hub
        .publish(
            user_id,
            "sync",
            serde_json::json!({
                "project_id": project_id,
                "episodes_synced": episodes_synced,
                "commits_synced": commits_synced,
                "outcome_factor_permille": gate.outcome_factor_permille,
            }),
        )
        .await;

    Ok(Json(SyncResponse {
        api_version: "v2",
        status: "synced",
        device_verified,
        project_id,
        user_id,
        repository_id,
        annotations_synced,
        episodes_synced,
        transcript_turns_synced,
        prompt_events_synced,
        harness_events_synced,
        token_usage_synced: req.token_usage.len(),
        prompt_metrics_synced,
        user_feedback_synced,
        hardware_review_required,
        tampered_request,
        github_url: github_url.map(|(o, n)| format!("https://github.com/{}/{}", o, n)),
        commits_synced,
        outcome_factor_permille: Some(gate.outcome_factor_permille),
        github_gate_reason: Some(gate.reason),
    }))
}

fn newest_activity_ms(episodes: &[LocalEpisode], prompts: &[LocalPromptEvent]) -> i64 {
    episodes
        .iter()
        .map(|episode| episode.ended_at.0)
        .chain(prompts.iter().map(|prompt| prompt.occurred_at_unix_ms))
        .max()
        .unwrap_or(0)
}

/// Find the project a folder syncs to, or create it. A renamed or merged
/// project is found through the name it used to sync under.
async fn resolve_project(
    db: &sqlx::PgPool,
    user_id: i64,
    name: &str,
    newest_activity_ms: i64,
) -> Result<i64, sqlx::Error> {
    let known: Option<i64> = sqlx::query_scalar(
        "SELECT project_id FROM project_sync_names WHERE owner_id = $1 AND name = $2",
    )
    .bind(user_id)
    .bind(name)
    .fetch_optional(db)
    .await?;
    let project_id = match known {
        Some(id) => id,
        None => {
            sqlx::query_scalar(
                "INSERT INTO projects (name, owner_id, private) \
                 VALUES ($1, $2, true) \
                 ON CONFLICT (owner_id, name) DO UPDATE SET name = projects.name \
                 RETURNING id",
            )
            .bind(name)
            .bind(user_id)
            .fetch_one(db)
            .await?
        }
    };
    // Work done after the deletion brings a project back. Older activity does
    // not, so a sync that was already queued cannot undo the deletion.
    sqlx::query(
        "UPDATE projects SET deleted_at = NULL \
         WHERE id = $1 AND deleted_at < to_timestamp($2::double precision / 1000)",
    )
    .bind(project_id)
    .bind(newest_activity_ms)
    .execute(db)
    .await?;
    Ok(project_id)
}

async fn record_hardware_review_flags(
    db: &sqlx::PgPool,
    user_id: i64,
    hashes: &[String],
) -> Result<(), StatusCode> {
    if hashes.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await.map_err(|error| sync_db_error(&error))?;
    for hash in hashes {
        let cluster_key = format!("banned-hardware:{hash}");
        let cluster_id: i64 = sqlx::query_scalar(
            "INSERT INTO review_clusters (cluster_key) VALUES ($1) \
             ON CONFLICT (cluster_key) DO UPDATE SET updated_at = now() RETURNING id",
        )
        .bind(&cluster_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        let dedupe_key = format!("banned-hardware:{user_id}:{hash}");
        let case_id: i64 = sqlx::query_scalar(
            "INSERT INTO review_cases (cluster_id, subject_user_id, dedupe_key, priority, summary) \
             VALUES ($1, $2, $3, 50, 'Banned hardware identity observed during sync; review required') \
             ON CONFLICT (dedupe_key) DO UPDATE SET updated_at = now(), \
               status = CASE WHEN review_cases.status IN ('passed', 'closed') THEN 'open' ELSE review_cases.status END \
             RETURNING id",
        )
        .bind(cluster_id)
        .bind(user_id)
        .bind(&dedupe_key)
        .fetch_one(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
        sqlx::query(
            "INSERT INTO review_case_edges (case_id, edge_type, strength, subject_value) \
             VALUES ($1, 'banned_hardware_identity', 'strong', $2) \
             ON CONFLICT (case_id, edge_type, subject_value) WHERE related_user_id IS NULL \
             DO UPDATE SET observed_at = now()",
        )
        .bind(case_id)
        .bind(hash)
        .execute(&mut *tx)
        .await
        .map_err(|error| sync_db_error(&error))?;
    }
    tx.commit().await.map_err(|error| sync_db_error(&error))
}

fn merge_hardware_review_hashes(mut presented: Vec<String>, linked: Vec<String>) -> Vec<String> {
    presented.extend(linked);
    presented.sort_unstable();
    presented.dedup();
    presented
}

#[derive(Debug, PartialEq, Eq)]
struct GateDecision {
    outcome_factor_permille: i32,
    reason: &'static str,
    repository_public: Option<bool>,
    github_observed: bool,
}

fn gate_from_facts(repository_public: Option<bool>, head_exists: Option<bool>) -> GateDecision {
    let (outcome_factor_permille, reason) = match (repository_public, head_exists) {
        (Some(true), Some(true)) => (1000, "verified"),
        (Some(false), _) => (0, "private_or_nonpublic_repository"),
        (None, _) => (0, "github_unavailable"),
        (_, Some(false)) => (0, "head_not_found_in_repository"),
        (_, None) => (0, "github_unavailable"),
    };
    GateDecision {
        outcome_factor_permille,
        reason,
        repository_public,
        github_observed: head_exists.is_some(),
    }
}

async fn github_submission_gate(owner: &str, name: &str, sha: &str) -> GateDecision {
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .user_agent("hackai-submission-gate")
        .build()
    else {
        return gate_from_facts(None, None);
    };
    let token = std::env::var("GITHUB_TOKEN").ok();
    let repository = client
        .get(format!("https://api.github.com/repos/{owner}/{name}"))
        .header("Accept", "application/vnd.github+json");
    let repository = match &token {
        Some(token) if !token.is_empty() => repository.bearer_auth(token),
        _ => repository,
    };
    let Ok(repository) = repository.send().await else {
        return gate_from_facts(None, None);
    };
    if !repository.status().is_success() {
        return gate_from_facts(None, None);
    }
    let Ok(repository) = repository.json::<serde_json::Value>().await else {
        return gate_from_facts(None, None);
    };
    let public = repository
        .get("private")
        .and_then(serde_json::Value::as_bool)
        .map(|private| !private);
    if public != Some(true) {
        return gate_from_facts(public, None);
    }

    let commit = client
        .get(format!(
            "https://api.github.com/repos/{owner}/{name}/commits/{sha}"
        ))
        .header("Accept", "application/vnd.github+json");
    let commit = match &token {
        Some(token) if !token.is_empty() => commit.bearer_auth(token),
        _ => commit,
    };
    match commit.send().await {
        Ok(response) if response.status().is_success() => gate_from_facts(public, Some(true)),
        Ok(response) if response.status() == reqwest::StatusCode::NOT_FOUND => {
            gate_from_facts(public, Some(false))
        }
        Ok(_) | Err(_) => gate_from_facts(public, None),
    }
}

/// Parse a GitHub remote URL into (owner, name).
/// Supports: https://github.com/owner/name, https://github.com/owner/name.git, git@github.com:owner/name.git
/// Remove blocks replaced by a newer snapshot and close their open reviews.
/// Blocks an admin already approved or rejected are kept.
async fn drop_superseded_episodes(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ids: &[i64],
) -> Result<(), StatusCode> {
    if ids.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "WITH dropped AS ( \
             DELETE FROM productive_episodes \
             WHERE id = ANY($1) AND pre_init_review_status IN ('not_applicable', 'pending') \
             RETURNING id \
         ) \
         UPDATE review_cases SET status = 'closed', updated_at = now() \
         WHERE dedupe_key IN (SELECT 'pre-init-episode:' || id FROM dropped)",
    )
    .bind(ids)
    .execute(&mut **tx)
    .await
    .map_err(|error| sync_db_error(&error))?;
    Ok(())
}

/// Same hash as the CLI's `episode_id_for_group`.
fn legacy_aider_group(session: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("Aider:{session}"));
    hasher.update(0_i64.to_le_bytes());
    format!("ep-{}", hex::encode(hasher.finalize()))
}

fn parse_github_url(url: &str) -> Option<(String, String)> {
    let s = url.trim();
    // HTTPS: https://github.com/owner/name(.git)?
    if let Some(rest) = s.strip_prefix("https://github.com/") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() >= 2 {
            let owner = parts[0].to_string();
            let name = parts[1].trim_end_matches(".git").to_string();
            if valid_github_component(&owner) && valid_github_component(&name) {
                return Some((owner, name));
            }
        }
    }
    // SSH: git@github.com:owner/name(.git)?
    if let Some(rest) = s.strip_prefix("git@github.com:") {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() >= 2 {
            let owner = parts[0].to_string();
            let name = parts[1].trim_end_matches(".git").to_string();
            if valid_github_component(&owner) && valid_github_component(&name) {
                return Some((owner, name));
            }
        }
    }
    None
}

fn valid_commit_hash(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn valid_github_component(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Server secret used to key the HMAC that sanitizes file paths before storage.
/// Configure via FILES_TOUCHED_HMAC_SECRET; a fallback keeps dev/tests working.
fn files_hmac_secret(state: &AppState) -> &'static [u8] {
    static SECRET: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    SECRET.get_or_init(|| {
        std::env::var("FILES_TOUCHED_HMAC_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty())
            .map(String::into_bytes)
            .unwrap_or_else(|| {
                if state.auth.session_signing_key.is_empty() {
                    uuid::Uuid::new_v4().to_string().into_bytes()
                } else {
                    state.auth.session_signing_key.clone().into_bytes()
                }
            })
    })
}

/// HMAC-SHA256 built from the already-dependency `sha2` crate (no new dependency).
/// Returns the raw 32-byte digest.
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k.copy_from_slice(&sha2::Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner_key = k;
    let mut outer_key = k;
    for i in 0..BLOCK {
        inner_key[i] ^= 0x36;
        outer_key[i] ^= 0x5c;
    }
    let mut hasher = sha2::Sha256::new();
    hasher.update(inner_key);
    hasher.update(message);
    let inner = hasher.finalize();
    let mut hasher = sha2::Sha256::new();
    hasher.update(outer_key);
    hasher.update(inner);
    let mut out = [0u8; 32];
    out.copy_from_slice(&hasher.finalize());
    out
}

/// Pure bounds check for an episode's credit claims. Returns false (skip) when
/// any claim exceeds the i64 range or the elapsed session duration. Never
/// clamps: out-of-range claims are rejected outright.
fn valid_episode(episode: &LocalEpisode) -> bool {
    if episode.session_titles.len() > 12
        || !episode
            .session_titles
            .iter()
            .all(|title| safe_metadata(title, 120))
    {
        return false;
    }
    !(episode.session.is_empty()
        || episode.session.len() > 128
        || episode.ended_at.0 < episode.started_at.0
        || episode.distinct_signatures.len() > 64
        || episode.files_touched.len() > 256
        || episode.buckets.len() > 512
        || episode.transcript_turns.len() > hackai_schema::routes::MAX_TRANSCRIPT_TURNS
        || episode
            .distinct_signatures
            .iter()
            .any(|value| value.len() != 64)
        || episode
            .files_touched
            .iter()
            .any(|value| value.is_empty() || value.len() > 1_024)
        || episode
            .transcript_turns
            .iter()
            .any(|turn| !valid_transcript_turn(turn))
        || episode
            .harness
            .as_deref()
            .is_some_and(|harness| !valid_harness(harness)))
        && episode_claims_within_bounds(episode)
        && episode.credit_timeline.as_deref().is_none_or(|timeline| {
            crate::credit::valid_timeline(timeline, episode.started_at.0, episode.ended_at.0)
        })
        && episode
            .pesdo_score_permille
            .is_none_or(|score| score <= 1000)
        && (0..=253_402_300_799_999).contains(&episode.started_at.0)
        && (0..=253_402_300_799_999).contains(&episode.ended_at.0)
}

fn episode_claims_within_bounds(episode: &LocalEpisode) -> bool {
    let started_seconds = episode.started_at.0 / 1_000;
    let ended_seconds = episode.ended_at.0 / 1_000;
    let elapsed = ended_seconds - started_seconds;
    if elapsed < 0 {
        return false;
    }
    let max_credit: u64 = u64::try_from(i64::MAX).ok().unwrap_or(0);
    let elapsed_u64: u64 = u64::try_from(elapsed).ok().unwrap_or(0);
    let timed_seconds = episode
        .activity_seconds
        .values()
        .copied()
        .fold(0_u64, u64::saturating_add);
    episode
        .activity_seconds
        .keys()
        .all(|kind| matches!(kind.as_str(), "writing" | "reading" | "waiting"))
        && timed_seconds <= elapsed_u64.saturating_add(600)
        && episode.human_edit_seconds <= max_credit
        && episode.agent_edit_seconds <= max_credit
        && episode.credited_seconds <= max_credit
        && episode.credited_seconds <= elapsed_u64
        && episode
            .human_edit_seconds
            .saturating_add(episode.agent_edit_seconds)
            <= elapsed_u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_kms_retries_only_transient_edge_and_server_errors() {
        assert!(retryable_receipt_kms_response(
            reqwest::StatusCode::FORBIDDEN,
            b"error code: 1010"
        ));
        assert!(!retryable_receipt_kms_response(
            reqwest::StatusCode::FORBIDDEN,
            b"invalid bearer token"
        ));
        assert!(retryable_receipt_kms_response(
            reqwest::StatusCode::TOO_MANY_REQUESTS,
            b"rate limited"
        ));
        assert!(retryable_receipt_kms_response(
            reqwest::StatusCode::BAD_GATEWAY,
            b"upstream error"
        ));
        assert!(!retryable_receipt_kms_response(
            reqwest::StatusCode::BAD_REQUEST,
            b"invalid message"
        ));
    }

    #[test]
    fn device_signature_binds_method_route_credential_and_body() {
        let token_hash = [0xab; 32];
        let sync = device_signature_message(&token_hash, hackai_schema::routes::UPLOAD, "bodyhash");
        let evidence =
            device_signature_message(&token_hash, hackai_schema::routes::EVIDENCE, "bodyhash");
        assert_eq!(
            sync,
            format!(
                "hackai-upload-v3\nPOST\n{}\n{}\nbodyhash",
                hackai_schema::routes::UPLOAD,
                "ab".repeat(32)
            )
        );
        assert_ne!(sync, evidence);
        assert_ne!(
            sync,
            device_signature_message(&token_hash, hackai_schema::routes::UPLOAD_BULK, "bodyhash")
        );
        assert_ne!(
            sync,
            device_signature_message(&[0xac; 32], hackai_schema::routes::UPLOAD, "bodyhash")
        );
        assert_ne!(
            sync,
            device_signature_message(&token_hash, hackai_schema::routes::UPLOAD, "otherhash")
        );
    }

    #[test]
    fn mldsa_upload_proof_uses_the_expected_wire_sizes() {
        use aws_lc_rs::signature::{KeyPair, ML_DSA_65, ML_DSA_65_SIGNING, PqdsaKeyPair};

        let key = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING);
        assert!(key.is_ok());
        let Ok(key) = key else { return };
        let public_key = key.public_key();
        assert_eq!(public_key.as_ref().len(), 1952);

        let message =
            device_signature_message(&[0xab; 32], hackai_schema::routes::UPLOAD, "bodyhash");
        let mut signature = vec![0; ML_DSA_65_SIGNING.signature_len()];
        let signed = key.sign(message.as_bytes(), &mut signature);
        assert!(signed.is_ok());
        let Ok(signature_length) = signed else { return };
        signature.truncate(signature_length);
        assert_eq!(signature.len(), 3309);
        assert!(
            aws_lc_rs::signature::UnparsedPublicKey::new(&ML_DSA_65, public_key.as_ref())
                .verify(message.as_bytes(), &signature)
                .is_ok()
        );
        let unrelated = PqdsaKeyPair::generate(&ML_DSA_65_SIGNING);
        let Ok(unrelated) = unrelated else { return };
        assert!(upload_signature_matches(
            &[
                unrelated.public_key().as_ref().to_vec(),
                public_key.as_ref().to_vec(),
            ],
            message.as_bytes(),
            &signature,
        ));
        assert!(!upload_signature_matches(
            &[unrelated.public_key().as_ref().to_vec()],
            message.as_bytes(),
            &signature,
        ));
    }

    #[test]
    fn kms_sign_response_is_wrapped_into_the_receipt_contract() -> Result<(), StatusCode> {
        let key = "ffca2fc0-c951-43f4-a2a3-667ce4a1d074";
        let message = "eyJ0eXBlIjoiaGFja2FpLXVwbG9hZC1yZWNlaXB0LXYxIn0";
        let signature = "A".repeat(4412);
        let signed = serde_json::json!({
            "key_id": key,
            "version": 2,
            "signature_base64url": signature,
        });
        let receipt = upload_receipt_from_kms(&signed, key, message)?;
        assert_eq!(receipt["algorithm"], "ML-DSA-65");
        assert_eq!(receipt["key_id"], key);
        assert_eq!(receipt["key_version"], 2);
        assert_eq!(receipt["message_base64"], message);
        assert_eq!(receipt["signature_base64url"], signature);

        let wrong_key = serde_json::json!({
            "key_id": "00000000-0000-0000-0000-000000000000",
            "version": 2,
            "signature_base64url": "A".repeat(4412),
        });
        assert!(upload_receipt_from_kms(&wrong_key, key, message).is_err());
        let short_signature = serde_json::json!({
            "key_id": key,
            "version": 2,
            "signature_base64url": "A",
        });
        assert!(upload_receipt_from_kms(&short_signature, key, message).is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires HACKAI_RECEIPT_KMS_URL/KEY_ID/TOKEN and network access"]
    async fn kms_receipt_signing_round_trip() -> Result<(), Box<dyn std::error::Error>> {
        use aws_lc_rs::signature::{ML_DSA_65, UnparsedPublicKey};
        use base64::{
            Engine as _,
            engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
        };

        let Some(url) = receipt_kms_env("HACKAI_RECEIPT_KMS_URL") else {
            return Ok(());
        };
        let key = receipt_kms_env("HACKAI_RECEIPT_KMS_KEY_ID").ok_or("receipt key id")?;
        let claims = serde_json::json!({
            "type": "hackai-upload-receipt-v1",
            "status": "received",
            "account_id": "00000000-0000-0000-0000-000000000000",
            "project_id": "00000000-0000-0000-0000-000000000000",
            "batch_id": "kms-live-test",
            "body_sha256": "0".repeat(64),
            "received_at_unix_ms": 0,
        });
        let receipt = sign_upload_receipt(claims)
            .await
            .map_err(|status| format!("KMS signing failed with HTTP {status}"))?
            .ok_or("receipt signing is not configured")?;
        assert_eq!(receipt["algorithm"], "ML-DSA-65");
        assert_eq!(receipt["key_id"], key);
        let message = STANDARD.decode(
            receipt["message_base64"]
                .as_str()
                .ok_or("receipt message missing")?,
        )?;
        let signature = URL_SAFE_NO_PAD.decode(
            receipt["signature_base64url"]
                .as_str()
                .ok_or("receipt signature missing")?,
        )?;
        let public: serde_json::Value = reqwest::Client::new()
            .get(format!(
                "{}/v1/keys/{key}/public",
                url.trim_end_matches('/')
            ))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let public_key = URL_SAFE_NO_PAD.decode(
            public["public_key"]["pub"]
                .as_str()
                .ok_or("KMS public key missing")?,
        )?;
        UnparsedPublicKey::new(&ML_DSA_65, public_key)
            .verify(&message, &signature)
            .map_err(|_| "KMS receipt signature did not verify")?;
        Ok(())
    }

    #[test]
    fn signed_uploads_are_required_unless_explicitly_disabled() {
        assert!(signed_uploads_required(None));
        assert!(signed_uploads_required(Some("1")));
        assert!(signed_uploads_required(Some("true")));
        assert!(!signed_uploads_required(Some("0")));
    }

    #[test]
    fn banned_hardware_is_deduplicated_for_review() {
        let hashes = merge_hardware_review_hashes(
            vec!["a".repeat(64), "b".repeat(64)],
            vec!["b".repeat(64), "c".repeat(64)],
        );
        assert_eq!(hashes, ["a".repeat(64), "b".repeat(64), "c".repeat(64)]);
        assert!(!hashes.is_empty());
        assert!(merge_hardware_review_hashes(Vec::new(), Vec::new()).is_empty());
    }

    #[test]
    fn sync_accepts_new_copilot_and_cline_hook_events() {
        let event = |harness: &str, name: &str| LocalHarnessEvent {
            schema_version: 1,
            harness: harness.to_owned(),
            event: name.to_owned(),
            session_id: "session-1".to_owned(),
            occurred_at_unix_ms: 1_800_000_000_000,
            tool_category: "other".to_owned(),
            outcome: "observed".to_owned(),
            prompt_id: None,
        };

        for (harness, name) in [
            ("copilot", "session-start"),
            ("copilot", "user-prompt"),
            ("copilot", "post-tool"),
            ("copilot", "turn-end"),
            ("copilot", "session-end"),
            ("cline", "session-start"),
            ("cline", "session-resume"),
            ("cline", "interrupt"),
            ("cline", "user-prompt"),
            ("cline", "pre-tool"),
            ("cline", "post-tool"),
            ("acp", "session-start"),
            ("acp", "user-prompt"),
            ("acp", "turn-start"),
            ("acp", "pre-tool"),
            ("acp", "post-tool"),
            ("acp", "turn-end"),
            ("gemini", "before-agent"),
        ] {
            assert!(
                valid_harness_event(&event(harness, name)),
                "expected {harness} {name} event to pass sync validation"
            );
        }

        assert!(!valid_harness_event(&event("copilot", "unknown-event")));
        assert!(!valid_harness_event(&event(
            "unknown-harness",
            "user-prompt"
        )));
    }

    #[test]
    fn sync_keeps_lifecycle_markers_and_discards_empty_tool_observations() {
        let event = |name: &str, tool_category: &str, outcome: &str| LocalHarnessEvent {
            schema_version: 1,
            harness: "copilot".to_owned(),
            event: name.to_owned(),
            session_id: "session-1".to_owned(),
            occurred_at_unix_ms: 1_800_000_000_000,
            tool_category: tool_category.to_owned(),
            outcome: outcome.to_owned(),
            prompt_id: None,
        };

        for lifecycle in [
            "session-start",
            "session-resume",
            "session-end",
            "turn-end",
            "interrupt",
        ] {
            assert!(should_store_harness_event(&event(
                lifecycle, "other", "observed"
            )));
        }
        assert!(!should_store_harness_event(&event(
            "post-tool",
            "other",
            "observed"
        )));
        assert!(should_store_harness_event(&event(
            "post-tool",
            "other",
            "error"
        )));
        assert!(should_store_harness_event(&event(
            "post-tool",
            "edit",
            "observed"
        )));
    }

    #[test]
    fn sync_accepts_cli_verification_and_legacy_none() -> Result<(), serde_json::Error> {
        for label in [
            serde_json::to_value(hackai_schema::VerificationState::NotApplicable)?,
            serde_json::json!("none"),
        ] {
            let turn: LocalTranscriptTurn = serde_json::from_value(serde_json::json!({
                "event_id": "turn-one",
                "user_act": "specify",
                "act_confidence_permille": 500,
                "new_information": "high",
                "prompt_length_bucket": 2,
                "fullcaps": false,
                "answers_question": false,
                "agent_state": "blocked",
                "verification": label,
                "files_changed_bucket": 0,
                "tool_errors": 0
            }))?;
            assert!(valid_transcript_turn(&turn));
            assert_eq!(
                turn.verification,
                hackai_schema::VerificationState::NotApplicable
            );
        }
        Ok(())
    }

    #[test]
    fn sync_decodes_numeric_transcript_codes() -> Result<(), serde_json::Error> {
        let turn: LocalTranscriptTurn = serde_json::from_value(serde_json::json!({
            "event_id": "turn-one",
            "user_act": 3,
            "act_confidence_permille": 500,
            "new_information": 3,
            "prompt_length_bucket": 2,
            "fullcaps": false,
            "answers_question": false,
            "agent_state": 4,
            "verification": 0,
            "files_changed_bucket": 0,
            "tool_errors": 0
        }))?;
        assert_eq!(turn.user_act, "steer");
        assert_eq!(turn.new_information, "high");
        assert_eq!(turn.agent_state, "edited_green");
        assert_eq!(turn.verification, hackai_schema::VerificationState::Green);
        assert!(valid_transcript_turn(&turn));
        Ok(())
    }

    #[test]
    fn github_gate_requires_public_repo_and_observed_head() {
        assert_eq!(
            gate_from_facts(Some(true), Some(true)).outcome_factor_permille,
            1000
        );
        for decision in [
            gate_from_facts(Some(false), Some(true)),
            gate_from_facts(Some(true), Some(false)),
            gate_from_facts(Some(true), None),
            gate_from_facts(None, None),
        ] {
            assert_eq!(decision.outcome_factor_permille, 0);
        }
    }

    #[test]
    fn commit_hashes_are_bounded_lowercase_hex() {
        assert!(valid_commit_hash(&"a".repeat(40)));
        assert!(valid_commit_hash(&"0123456789abcdef".repeat(4)));
        assert!(!valid_commit_hash(&"A".repeat(40)));
        assert!(!valid_commit_hash("not-a-sha"));
    }

    #[test]
    fn episode_claims_are_rejected_when_out_of_bounds() {
        let ep =
            |human: u64, agent: u64, credited: u64, started_ms: i64, ended_ms: i64| LocalEpisode {
                session_titles: Vec::new(),
                session_group: None,
                formula_version: 1,
                started_at: LocalTime(started_ms),
                ended_at: LocalTime(ended_ms),
                session: "s".into(),
                harness: None,
                attempts: 1,
                pesdo_score_permille: Some(750),
                distinct_signatures: vec![],
                files_touched: vec![],
                human_edit_seconds: human,
                activity_seconds: Default::default(),
                agent_edit_seconds: agent,
                resolved: false,
                credited_seconds: credited,
                credit_timeline: None,
                buckets: vec![],
                transcript_turns: vec![],
            };
        let one_hour = 3600;
        // Within bounds: accepted.
        assert!(episode_claims_within_bounds(&ep(
            100,
            100,
            200,
            0,
            one_hour * 1000
        )));
        // Credited exceeds elapsed: rejected (never clamped).
        assert!(!episode_claims_within_bounds(&ep(
            100,
            100,
            4000,
            0,
            one_hour * 1000
        )));
        // Human + agent exceeds elapsed: rejected.
        assert!(!episode_claims_within_bounds(&ep(
            2000,
            2000,
            100,
            0,
            one_hour * 1000
        )));
        // i64 range overflow on human or credited: rejected.
        assert!(!episode_claims_within_bounds(&ep(
            u64::MAX,
            0,
            0,
            0,
            one_hour * 1000
        )));
        assert!(!episode_claims_within_bounds(&ep(
            0,
            0,
            u64::MAX,
            0,
            one_hour * 1000
        )));
        // Negative elapsed: rejected.
        assert!(!episode_claims_within_bounds(&ep(
            0,
            0,
            0,
            one_hour * 1000,
            0
        )));
    }
}

#![forbid(unsafe_code)]

//! Ingest endpoints: native `/v1/events` and WakaTime-compatible
//! `/api/hackatime/v1/users/current/heartbeats.bulk`.
//!
//! Real Postgres persistence against the hackatime-derived schema.
//! User identity comes from the Hack Club Auth session cookie (`sub`); never from the body.

use crate::AppState;
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::Row;
use sqlx::types::Json as SqlxJson;

const VALID_EVENT_KINDS: &[&str] = &[
    "PromptSubmitted",
    "ToolStarted",
    "ToolFinished",
    "HumanEdit",
    "GitCommit",
    "SessionEnded",
    "Annotation",
    "QueueOperation",
    "AgentTurnEnd",
    "ToolCall",
    "ToolResult",
    "PermissionRequest",
    "PermissionDecision",
    "Interrupt",
    "TestRun",
    "BuildRun",
    "Commit",
    "Compaction",
    "Clear",
    "Resume",
    "SessionStart",
    "SessionEnd",
];

const MAX_EVENTS_PER_BATCH: usize = 100;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeEvent {
    pub id: String,
    pub occurred_at: i64,
    pub kind: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeEventsBatch {
    pub events: Vec<NativeEvent>,
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/v1/events", post(native_events))
        .route(
            "/api/hackatime/v1/users/current/heartbeats.bulk",
            post(waka_heartbeats_bulk),
        )
}

async fn native_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(batch): Json<NativeEventsBatch>,
) -> Result<StatusCode, StatusCode> {
    if batch.events.is_empty() || batch.events.len() > MAX_EVENTS_PER_BATCH {
        return Err(StatusCode::BAD_REQUEST);
    }

    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // Cooldown: reject ingest while the user is in cooldown.
    if crate::auth::is_user_in_cooldown(&state.db, &sub).await {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }

    let user_id = get_or_create_user(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    for event in &batch.events {
        if event.id.is_empty() {
            return Err(StatusCode::BAD_REQUEST);
        }
        if !VALID_EVENT_KINDS.contains(&event.kind.as_str()) {
            return Err(StatusCode::BAD_REQUEST);
        }
        sqlx::query(
            "INSERT INTO events (id, user_id, occurred_at, payload) \
             VALUES ($1, $2, to_timestamp($3), $4) \
             ON CONFLICT (id) DO NOTHING",
        )
        .bind(&event.id)
        .bind(user_id)
        .bind(event.occurred_at as f64 / 1000.0)
        .bind(SqlxJson(&serde_json::json!({"kind": event.kind})))
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::CREATED)
}

async fn waka_heartbeats_bulk(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(batch): Json<serde_json::Value>,
) -> Result<(StatusCode, Json<serde_json::Value>), StatusCode> {
    let records: Vec<serde_json::Value> = batch.as_array().ok_or(StatusCode::BAD_REQUEST)?.to_vec();

    if records.is_empty() || records.len() > MAX_EVENTS_PER_BATCH {
        return Err(StatusCode::BAD_REQUEST);
    }

    let sub = crate::auth::extract_wakatime_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // Cooldown: reject ingest while the user is in cooldown.
    if crate::auth::is_user_in_cooldown(&state.db, &sub).await {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }

    let user_id = get_or_create_user(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    for record in &records {
        let time = record
            .get("time")
            .and_then(|v| v.as_f64())
            .ok_or(StatusCode::BAD_REQUEST)?;
        let dedupe_key = heartbeat_dedupe_key(record)?;

        sqlx::query(
            "INSERT INTO heartbeats (user_id, time, dedupe_key, category, language, editor, \
             is_write, line_additions, line_deletions, ai_model, ai_session, \
             ai_prompt_length, ai_line_changes, human_line_changes, source, source_type, \
             machine_hash, operating_system) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18) \
             ON CONFLICT (user_id, dedupe_key) DO NOTHING",
        )
        .bind(user_id)
        .bind(time)
        .bind(dedupe_key)
        .bind(heartbeat_text(record, "category")?)
        .bind(heartbeat_text(record, "language")?)
        .bind(heartbeat_text(record, "editor")?)
        .bind(record.get("is_write").and_then(|v| v.as_bool()))
        .bind(record.get("line_additions").and_then(|v| v.as_i64()).map(|v| v as i32))
        .bind(record.get("line_deletions").and_then(|v| v.as_i64()).map(|v| v as i32))
        .bind(heartbeat_text(record, "ai_model")?)
        .bind(heartbeat_text(record, "ai_session")?)
        .bind(record.get("ai_prompt_length").and_then(|v| v.as_i64()).map(|v| v as i32))
        .bind(record.get("ai_line_changes").and_then(|v| v.as_i64()).map(|v| v as i32))
        .bind(record.get("human_line_changes").and_then(|v| v.as_i64()).map(|v| v as i32))
        .bind(heartbeat_text(record, "source")?.unwrap_or("hackai"))
        .bind(heartbeat_text(record, "source_type")?.unwrap_or("manual"))
        .bind(heartbeat_text(record, "machine_hash")?)
        .bind(heartbeat_text(record, "operating_system")?)
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // WakaTime clients keep a heartbeat queued until they read a status for it.
    let responses = vec![serde_json::json!([{}, 201]); records.len()];
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "responses": responses })),
    ))
}

/// Standard WakaTime plugins send no `dedupe_key`. Hash the whole heartbeat
/// instead, so a retry of the same one is still stored once.
fn heartbeat_dedupe_key(record: &serde_json::Value) -> Result<String, StatusCode> {
    Ok(heartbeat_text(record, "dedupe_key")?.map_or_else(
        || {
            format!(
                "sha256:{}",
                hex::encode(Sha256::digest(record.to_string().as_bytes()))
            )
        },
        str::to_owned,
    ))
}

/// PostgreSQL text values cannot contain NUL bytes. Reject such heartbeat
/// fields as malformed input instead of turning a database constraint error
/// into an HTTP 500.
fn heartbeat_text<'a>(
    record: &'a serde_json::Value,
    field: &str,
) -> Result<Option<&'a str>, StatusCode> {
    let value = record.get(field).and_then(serde_json::Value::as_str);
    if value.is_some_and(|text| text.contains('\0')) {
        return Err(StatusCode::BAD_REQUEST);
    }
    Ok(value)
}

async fn get_or_create_user(
    db: &sqlx::Pool<sqlx::Postgres>,
    sub: &str,
) -> Result<i64, sqlx::Error> {
    // Find existing user by auth_subject, otherwise create one with username = sub.
    let row = sqlx::query("SELECT id FROM users WHERE auth_subject = $1")
        .bind(sub)
        .fetch_optional(db)
        .await?;

    match row {
        Some(r) => Ok(r.try_get::<i64, _>("id")?),
        None => {
            let row = sqlx::query(
                "INSERT INTO users (username, auth_subject) VALUES ($1, $2) RETURNING id",
            )
            .bind(sub)
            .bind(sub)
            .fetch_one(db)
            .await?;
            Ok(row.try_get::<i64, _>("id")?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{heartbeat_dedupe_key, heartbeat_text};
    use axum::http::StatusCode;
    use serde_json::json;

    #[test]
    fn heartbeat_text_rejects_postgres_nul_values() {
        let record = json!({ "category": "bad\0value" });
        assert_eq!(
            heartbeat_text(&record, "category"),
            Err(StatusCode::BAD_REQUEST)
        );
    }

    #[test]
    fn heartbeats_without_a_dedupe_key_get_a_stable_one() {
        let first = json!({ "entity": "main.rs", "time": 1.5 });
        let later = json!({ "entity": "main.rs", "time": 2.5 });
        assert_eq!(heartbeat_dedupe_key(&first), heartbeat_dedupe_key(&first));
        assert_ne!(heartbeat_dedupe_key(&first), heartbeat_dedupe_key(&later));
        assert_eq!(
            heartbeat_dedupe_key(&json!({ "dedupe_key": "mine" })),
            Ok("mine".to_owned())
        );
    }

    #[test]
    fn heartbeat_text_preserves_valid_optional_values() {
        let record = json!({ "category": "Rust" });
        assert_eq!(heartbeat_text(&record, "category"), Ok(Some("Rust")));
        assert_eq!(heartbeat_text(&record, "editor"), Ok(None));
    }
}

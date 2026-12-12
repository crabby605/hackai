#![forbid(unsafe_code)]

//! Admin session integrity review endpoint.
//! Shows real session time (deterministic validated-event elapsed) vs reported
//! session time plus their delta. Fraud-review signal only: never exposed on
//! public pages, never merged with scoring, never auto-punish.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::AppState;

#[derive(Clone, Debug, Serialize)]
pub struct SessionReview {
    pub session_key: String,
    pub user_id: i64,
    pub username: String,
    pub day: String,
    pub real_seconds: f64,
    pub reported_seconds: Option<f64>,
    pub delta_seconds: Option<f64>,
    pub event_count: i64,
    pub status: &'static str,
    pub evidence: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdminUser {
    pub id: i64,
    pub username: String,
    pub is_admin: bool,
    pub is_ultra_admin: bool,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub slack_id: Option<String>,
    pub avatar_url: Option<String>,
    pub country_code: Option<String>,
    pub profile_public: bool,
    pub leaderboard_opt_out: bool,
    pub projects: i64,
    pub episodes: i64,
    pub credited_seconds: i64,
    pub ysws_programs: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdminProject {
    pub id: i64,
    pub name: String,
    pub total_seconds: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub last_active: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AdminActivity {
    pub id: String,
    pub username: String,
    pub kind: String,
    pub occurred_at: String,
    pub payload: serde_json::Value,
    /// Attributed authorship of the event: human, agent, or unknown.
    pub authorship: Option<String>,
}

/// Advisory-only local-hook integrity evidence. It does not alter PESDO,
/// eligibility, or any user-facing score.
#[derive(Clone, Debug, Serialize)]
pub struct HarnessIntegrityReview {
    pub username: String,
    pub project_id: i64,
    pub harness: String,
    pub session_id: String,
    pub hook_events: i64,
    pub cadence_every: i64,
    pub cadence_remainder: i64,
    pub cadence_anomaly: bool,
    pub tampered_events: i64,
}

#[derive(Deserialize)]
pub struct AdminSessionsQuery {
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Deserialize)]
pub struct AdminUsersQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Deserialize)]
pub struct AdminActivityQuery {
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Deserialize)]
pub struct BanBody {
    #[serde(default)]
    pub until: Option<String>, // ISO-8601 timestamp; absent = indefinite ban
}

#[derive(Deserialize)]
pub struct AdminBody {
    pub is_admin: bool,
}

#[derive(Deserialize)]
pub struct HardwareBanBody {
    pub sha256_hash: String,
}

#[derive(Serialize)]
pub struct AdminInsights {
    pub users: i64,
    pub public_profiles: i64,
    pub projects: i64,
    pub episodes: i64,
    pub credited_seconds: i64,
    pub active_installations: i64,
    pub active_users_7d: i64,
    pub resolution_rate_permille: i64,
    pub failed_batches: i64,
    pub harnesses: Vec<serde_json::Value>,
    pub projects_list: Vec<serde_json::Value>,
    pub recently_active: Vec<serde_json::Value>,
    pub risky_cases: Vec<serde_json::Value>,
}

#[derive(Serialize, sqlx::FromRow)]
struct StatsCardSource {
    source: String,
    visits: i64,
}

async fn stats_card_sources(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<StatsCardSource>>, StatusCode> {
    require_admin(&state, &headers).await?;
    sqlx::query_as(
        "SELECT source, SUM(visits)::BIGINT AS visits
         FROM stats_card_referrals
         WHERE day >= (now() AT TIME ZONE 'UTC')::date - 29
         GROUP BY source ORDER BY visits DESC, source",
    )
    .fetch_all(&state.db)
    .await
    .map(Json)
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/v1/admin/stats-card-sources", get(stats_card_sources))
        .route("/api/v1/admin/sessions", get(list_sessions))
        .route("/api/v1/admin/users", get(list_users))
        .route("/api/v1/admin/audit-log", get(audit_log))
        .route("/api/v1/admin/pre-init-reviews", get(pre_init_reviews))
        .route(
            "/api/v1/admin/pre-init-reviews/{id}/approve",
            post(approve_pre_init_review),
        )
        .route(
            "/api/v1/admin/pre-init-reviews/{id}/reject",
            post(reject_pre_init_review),
        )
        .route("/api/v1/admin/users/{id}", get(get_user_review))
        .route(
            "/api/v1/admin/users/{id}/api-key",
            post(rotate_user_api_key),
        )
        .route(
            "/api/v1/admin/users/{id}/understanding",
            get(user_understanding),
        )
        .route("/api/v1/admin/users/{id}/admin", post(set_admin))
        .route("/api/v1/admin/users/{id}/projects", get(user_projects))
        .route("/api/v1/admin/users/{id}/time-export", get(time_export))
        .route("/api/v1/admin/review/{user_id}", get(review_export))
        .route("/api/v1/admin/users/{id}/feedback", get(user_feedback))
        .route("/api/v1/admin/activity", get(list_activity))
        .route("/api/v1/admin/insights", get(insights))
        .route(
            "/api/v1/admin/harness-integrity",
            get(list_harness_integrity),
        )
        .route("/api/v1/admin/users/{id}/ban", post(ban_user))
        .route("/api/v1/admin/users/{id}/unban", post(unban_user))
        .route("/api/v1/admin/users/{id}/shadow-ban", post(shadow_ban_user))
        .route("/api/v1/admin/users/{id}/unshadow", post(unshadow_user))
        .route("/api/v1/admin/users/{id}/cooldown", post(set_cooldown))
        .route(
            "/api/v1/admin/hardware-ban",
            post(ban_hardware).delete(unban_hardware),
        )
}

#[derive(Deserialize)]
struct PreInitDecisionBody {
    reason: String,
}

async fn pre_init_reviews(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    require_admin(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT e.id, e.user_id, u.username, u.display_name, p.id AS project_id, p.name AS project_name,
                e.harness, e.session_titles, e.started_at::TEXT AS started_at,
                e.human_edit_seconds, e.agent_edit_seconds, e.pre_init_candidate_credit_seconds
         FROM productive_episodes e JOIN users u ON u.id = e.user_id
         JOIN projects p ON p.id = e.project_id
         WHERE e.pre_init_review_status = 'pending'
         ORDER BY e.started_at ASC, e.id ASC LIMIT 500",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let items = rows.into_iter().map(|row| serde_json::json!({
        "id": row.try_get::<i64, _>("id").unwrap_or_default(),
        "user_id": row.try_get::<i64, _>("user_id").unwrap_or_default(),
        "username": row.try_get::<String, _>("username").unwrap_or_default(),
        "display_name": row.try_get::<Option<String>, _>("display_name").ok().flatten(),
        "project_id": row.try_get::<i64, _>("project_id").unwrap_or_default(),
        "project_name": row.try_get::<String, _>("project_name").unwrap_or_default(),
        "harness": row.try_get::<Option<String>, _>("harness").ok().flatten(),
        "session_titles": row.try_get::<Vec<String>, _>("session_titles").unwrap_or_default(),
        "started_at": row.try_get::<String, _>("started_at").unwrap_or_default(),
        "human_seconds": row.try_get::<i64, _>("human_edit_seconds").unwrap_or_default(),
        "agent_seconds": row.try_get::<i64, _>("agent_edit_seconds").unwrap_or_default(),
        "candidate_credit_seconds": row.try_get::<i64, _>("pre_init_candidate_credit_seconds").unwrap_or_default(),
    })).collect();
    Ok(Json(items))
}

async fn approve_pre_init_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<PreInitDecisionBody>,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let reason = body.reason.trim();
    if reason.is_empty() || reason.len() > 500 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let user_id: i64 = sqlx::query_scalar(
        "UPDATE productive_episodes
         SET pre_init_review_status = 'approved',
             credited_seconds = LEAST(pre_init_candidate_credit_seconds, human_edit_seconds)
         WHERE id = $1 AND pre_init_review_status = 'pending'
         RETURNING user_id",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    sqlx::query("INSERT INTO admin_audit_log (admin_user_id, action, target_user_id, target_session_key) SELECT $1, 'approve_pre_init_time', $2, session_key FROM productive_episodes WHERE id = $3")
        .bind(admin_id).bind(user_id).bind(id).execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Some(case_id) = sqlx::query_scalar::<_, i64>(
        "UPDATE review_cases SET status = 'passed', updated_at = now() \
         WHERE subject_user_id = $1 AND dedupe_key = $2 RETURNING id",
    )
    .bind(user_id)
    .bind(format!("pre-init-episode:{id}"))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        sqlx::query("INSERT INTO review_decisions (case_id, admin_user_id, decision, reason) VALUES ($1, $2, 'approve_with_note', $3)")
            .bind(case_id).bind(admin_id).bind(reason).execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn reject_pre_init_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<PreInitDecisionBody>,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let reason = body.reason.trim();
    if reason.is_empty() || reason.len() > 500 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let user_id: i64 = sqlx::query_scalar(
        "UPDATE productive_episodes SET pre_init_review_status = 'rejected', credited_seconds = 0 \
         WHERE id = $1 AND pre_init_review_status = 'pending' RETURNING user_id",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    sqlx::query("INSERT INTO admin_audit_log (admin_user_id, action, target_user_id, target_session_key) SELECT $1, 'reject_pre_init_time', $2, session_key FROM productive_episodes WHERE id = $3")
        .bind(admin_id).bind(user_id).bind(id).execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Some(case_id) = sqlx::query_scalar::<_, i64>(
        "UPDATE review_cases SET status = 'closed', updated_at = now() \
         WHERE subject_user_id = $1 AND dedupe_key = $2 RETURNING id",
    )
    .bind(user_id)
    .bind(format!("pre-init-episode:{id}"))
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        sqlx::query("INSERT INTO review_decisions (case_id, admin_user_id, decision, reason) VALUES ($1, $2, 'exclude_time', $3)")
            .bind(case_id).bind(admin_id).bind(reason).execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TimeExportQuery {
    project_id: Option<i64>,
    after_id: Option<i64>,
    limit: Option<u32>,
}

#[derive(Serialize, sqlx::FromRow)]
struct TimeExportRow {
    id: i64,
    project_id: Option<i64>,
    harness: Option<String>,
    started_at_ms: i64,
    ended_at_ms: i64,
    credited_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
    activity_seconds: Option<serde_json::Value>,
}

#[derive(Serialize)]
struct TimeExport {
    user_id: i64,
    sessions: Vec<TimeExportRow>,
    next_after_id: Option<i64>,
}

#[derive(Serialize)]
struct ReviewExport {
    schema_version: u8,
    user: ReviewUser,
    totals: ReviewTotals,
    sessions: Vec<TimeExportRow>,
    next_after_id: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ReviewUser {
    id: i64,
    username: String,
    profile_public: bool,
}

#[derive(Serialize, sqlx::FromRow)]
struct ReviewTotals {
    session_count: i64,
    credited_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
}

/// Stable, paginated review API for external verification dashboards.
/// Requires an authenticated admin session or an admin account API key.
async fn review_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Query(query): Query<TimeExportQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let user = sqlx::query_as::<_, ReviewUser>(
        "SELECT id, username, profile_public FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let totals = sqlx::query_as::<_, ReviewTotals>(
        "SELECT COUNT(*)::BIGINT AS session_count,
                COALESCE(SUM(LEAST(credited_seconds, human_edit_seconds)), 0)::BIGINT AS credited_seconds,
                COALESCE(SUM(human_edit_seconds), 0)::BIGINT AS human_seconds,
                COALESCE(SUM(agent_edit_seconds), 0)::BIGINT AS agent_seconds
         FROM productive_episodes WHERE user_id = $1
           AND ($2::BIGINT IS NULL OR project_id = $2)",
    )
    .bind(user_id)
    .bind(query.project_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as usize;
    let mut sessions = sqlx::query_as::<_, TimeExportRow>(
        "SELECT id, project_id, harness,
                (EXTRACT(EPOCH FROM started_at) * 1000)::BIGINT AS started_at_ms,
                (EXTRACT(EPOCH FROM ended_at) * 1000)::BIGINT AS ended_at_ms,
                LEAST(credited_seconds, human_edit_seconds)::BIGINT AS credited_seconds,
                COALESCE(human_edit_seconds, 0)::BIGINT AS human_seconds,
                COALESCE(agent_edit_seconds, 0)::BIGINT AS agent_seconds,
                activity_seconds
         FROM productive_episodes
         WHERE user_id = $1 AND id > $2
           AND ($3::BIGINT IS NULL OR project_id = $3)
         ORDER BY id LIMIT $4",
    )
    .bind(user_id)
    .bind(query.after_id.unwrap_or(0))
    .bind(query.project_id)
    .bind((limit + 1) as i64)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let has_more = sessions.len() > limit;
    sessions.truncate(limit);
    let next_after_id = sessions.last().filter(|_| has_more).map(|row| row.id);
    // Record that an external reviewer accessed this user's export.
    sqlx::query(
        "INSERT INTO admin_audit_log (admin_user_id, action, target_user_id) VALUES ($1, $2, $3)",
    )
    .bind(admin_id)
    .bind("review_export")
    .bind(user_id)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(ReviewExport {
            schema_version: 1,
            user,
            totals,
            sessions,
            next_after_id,
        }),
    ))
}

async fn time_export(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Query(query): Query<TimeExportQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    require_admin(&state, &headers).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as usize;
    let mut sessions = sqlx::query_as::<_, TimeExportRow>(
        "SELECT id, project_id, harness,
                (EXTRACT(EPOCH FROM started_at) * 1000)::BIGINT AS started_at_ms,
                (EXTRACT(EPOCH FROM ended_at) * 1000)::BIGINT AS ended_at_ms,
                LEAST(credited_seconds, human_edit_seconds)::BIGINT AS credited_seconds,
                COALESCE(human_edit_seconds, 0)::BIGINT AS human_seconds,
                COALESCE(agent_edit_seconds, 0)::BIGINT AS agent_seconds,
                activity_seconds
         FROM productive_episodes
         WHERE user_id = $1 AND id > $2
           AND ($3::BIGINT IS NULL OR project_id = $3)
         ORDER BY id
         LIMIT $4",
    )
    .bind(user_id)
    .bind(query.after_id.unwrap_or(0))
    .bind(query.project_id)
    .bind((limit + 1) as i64)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let has_more = sessions.len() > limit;
    sessions.truncate(limit);
    let next_after_id = sessions.last().filter(|_| has_more).map(|row| row.id);
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(TimeExport {
            user_id,
            sessions,
            next_after_id,
        }),
    ))
}

/// Detailed derived-only collaboration profile for staff review. This is never
/// routed through owner-facing APIs: users receive coaching language from the
/// session-improvement endpoint instead of this internal classification view.
async fn user_understanding(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT t.episode_id, t.turn_index, t.event_id, t.user_act, \
                t.act_confidence_permille, t.new_information, t.prompt_length_bucket, \
                t.fullcaps, t.answers_question, t.agent_state, t.verification, \
                t.files_changed_bucket, t.tool_errors, t.reason_codes::TEXT AS reason_codes \
         FROM derived_session_transcript_turns t \
         JOIN productive_episodes e ON e.id = t.episode_id \
         WHERE e.user_id = $1 ORDER BY t.episode_id DESC, t.turn_index ASC LIMIT 1000",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut high_information = 0_i64;
    let mut verified_green = 0_i64;
    let mut verification_red = 0_i64;
    let mut recovery_loops = 0_i64;
    let turns: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|row| {
            let information = row.try_get::<String, _>("new_information").unwrap_or_default();
            let agent_state = row.try_get::<String, _>("agent_state").unwrap_or_default();
            let verification = row.try_get::<String, _>("verification").unwrap_or_default();
            high_information += i64::from(information == "high");
            verified_green += i64::from(verification == "green");
            verification_red += i64::from(verification == "red");
            recovery_loops += i64::from(agent_state == "looping" || agent_state == "tool_error");
            serde_json::json!({
                "episode_id": row.try_get::<i64, _>("episode_id").unwrap_or_default().to_string(),
                "turn": row.try_get::<i32, _>("turn_index").unwrap_or_default() + 1,
                "event_id": row.try_get::<String, _>("event_id").unwrap_or_default(),
                "user_act": row.try_get::<String, _>("user_act").unwrap_or_default(),
                "act_confidence_permille": row.try_get::<i32, _>("act_confidence_permille").unwrap_or_default(),
                "new_information": information,
                "prompt_length_bucket": row.try_get::<i16, _>("prompt_length_bucket").unwrap_or_default(),
                "fullcaps": row.try_get::<bool, _>("fullcaps").unwrap_or(false),
                "answers_question": row.try_get::<bool, _>("answers_question").unwrap_or(false),
                "agent_state": agent_state,
                "verification": verification,
                "files_changed_bucket": row.try_get::<i16, _>("files_changed_bucket").unwrap_or_default(),
                "tool_errors": row.try_get::<i16, _>("tool_errors").unwrap_or_default(),
                "reason_codes": serde_json::from_str::<serde_json::Value>(&row.try_get::<String, _>("reason_codes").unwrap_or_else(|_| "[]".into())).unwrap_or_else(|_| serde_json::json!([])),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "user_id": id.to_string(),
        "understanding": {
            "turns_observed": turns.len(),
            "high_information_turns": high_information,
            "verified_green_turns": verified_green,
            "red_verification_turns": verification_red,
            "recovery_loop_or_tool_error_turns": recovery_loops,
            "scope": "derived classifications only; never raw prompt text, replies, code, paths, or tool output"
        },
        "turns": turns,
    })))
}

async fn insights(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AdminInsights>, StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    let users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let public_profiles: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE profile_public = TRUE")
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let projects: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM projects WHERE deleted_at IS NULL")
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let episodes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM productive_episodes")
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let credited_seconds: i64 = sqlx::query_scalar(
        "SELECT COALESCE(SUM(LEAST(credited_seconds, human_edit_seconds)), 0)::BIGINT FROM productive_episodes",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let active_installations: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM api_keys WHERE revoked_at IS NULL")
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let active_users_7d: i64 = sqlx::query_scalar("SELECT COUNT(DISTINCT user_id) FROM productive_episodes WHERE started_at >= now() - interval '7 days'")
        .fetch_one(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let resolved: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM productive_episodes WHERE resolved")
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let resolution_rate_permille = if episodes > 0 {
        resolved * 1000 / episodes
    } else {
        0
    };
    let failed_batches: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM tampered_sync_requests")
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let harness_rows = sqlx::query("SELECT trim(harness) AS harness, COUNT(*)::BIGINT AS sessions FROM productive_episodes WHERE NULLIF(trim(harness), '') IS NOT NULL GROUP BY trim(harness) ORDER BY sessions DESC")
        .fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut harness_totals = std::collections::HashMap::new();
    for row in harness_rows {
        let raw: String = row
            .try_get("harness")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let count: i64 = row
            .try_get("sessions")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        *harness_totals
            .entry(crate::modules::harnesses::harness_label(&raw).to_owned())
            .or_insert(0) += count;
    }
    let mut harness_totals: Vec<_> = harness_totals.into_iter().collect();
    harness_totals.sort_by(|(left_label, left_count), (right_label, right_count)| {
        right_count
            .cmp(left_count)
            .then_with(|| left_label.cmp(right_label))
    });
    let harnesses = harness_totals
        .into_iter()
        .map(|(harness, sessions)| serde_json::json!({ "harness": harness, "sessions": sessions }))
        .collect();
    let project_rows = sqlx::query("SELECT p.id, p.name, p.owner_id, u.username, u.display_name, ARRAY(SELECT DISTINCT trim(h.harness) FROM (SELECT harness FROM productive_episodes WHERE project_id = p.id UNION SELECT harness FROM harness_events WHERE project_id = p.id UNION SELECT harness FROM prompt_events WHERE project_id = p.id) h WHERE NULLIF(trim(h.harness), '') IS NOT NULL ORDER BY 1) AS harnesses, COUNT(e.id)::BIGINT AS episodes, COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds, EXTRACT(EPOCH FROM MAX(e.ended_at))::BIGINT * 1000 AS last_active FROM projects p JOIN users u ON u.id = p.owner_id LEFT JOIN productive_episodes e ON e.project_id = p.id WHERE p.deleted_at IS NULL GROUP BY p.id, u.username, u.display_name ORDER BY MAX(e.ended_at) DESC NULLS LAST LIMIT 100")
        .fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let projects_list = project_rows.into_iter().map(|row| serde_json::json!({
        "id": row.try_get::<i64, _>("id").unwrap_or_default().to_string(),
        "name": row.try_get::<String, _>("name").unwrap_or_else(|_| "local-project".into()),
        "owner_id": row.try_get::<i64, _>("owner_id").unwrap_or_default().to_string(),
        "username": row.try_get::<String, _>("username").unwrap_or_else(|_| "unknown".into()),
        "display_name": row.try_get::<Option<String>, _>("display_name").unwrap_or(None),
        "episodes": row.try_get::<i64, _>("episodes").unwrap_or(0),
        "harnesses": row.try_get::<Vec<String>, _>("harnesses").unwrap_or_default().iter()
            .map(|value| crate::modules::harnesses::harness_label(value))
            .collect::<std::collections::BTreeSet<_>>(),
        "credited_seconds": row.try_get::<i64, _>("credited_seconds").unwrap_or(0),
        "last_active": row.try_get::<Option<i64>, _>("last_active").unwrap_or(None),
    })).collect();
    let active_rows = sqlx::query("SELECT u.id, u.username, u.display_name, EXTRACT(EPOCH FROM MAX(e.ended_at))::BIGINT * 1000 AS last_active, COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds FROM users u JOIN productive_episodes e ON e.user_id = u.id GROUP BY u.id, u.username, u.display_name ORDER BY MAX(e.ended_at) DESC LIMIT 10")
        .fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let recently_active = active_rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "id": row.try_get::<i64, _>("id").unwrap_or_default().to_string(),
                "username": row.try_get::<String, _>("username").unwrap_or_default(),
                "display_name": row.try_get::<Option<String>, _>("display_name").unwrap_or(None),
                "last_active": row.try_get::<Option<i64>, _>("last_active").unwrap_or(None),
                "credited_seconds": row.try_get::<i64, _>("credited_seconds").unwrap_or(0),
            })
        })
        .collect();
    let case_rows = sqlx::query("SELECT c.id, c.subject_user_id, u.username, u.display_name, c.priority, c.status, c.summary, EXTRACT(EPOCH FROM c.opened_at)::BIGINT * 1000 AS opened_at FROM review_cases c JOIN users u ON u.id = c.subject_user_id WHERE c.status IN ('open', 'hold', 'sample') ORDER BY c.priority DESC, c.opened_at ASC LIMIT 10")
        .fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let risky_cases = case_rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "id": row.try_get::<i64, _>("id").unwrap_or_default().to_string(),
                "user_id": row.try_get::<i64, _>("subject_user_id").unwrap_or_default().to_string(),
                "username": row.try_get::<String, _>("username").unwrap_or_default(),
                "display_name": row.try_get::<Option<String>, _>("display_name").unwrap_or(None),
                "priority": row.try_get::<i64, _>("priority").unwrap_or(0),
                "status": row.try_get::<String, _>("status").unwrap_or_default(),
                "summary": row.try_get::<String, _>("summary").unwrap_or_default(),
                "opened_at": row.try_get::<Option<i64>, _>("opened_at").unwrap_or(None),
            })
        })
        .collect();
    Ok(Json(AdminInsights {
        users,
        public_profiles,
        projects,
        episodes,
        credited_seconds,
        active_installations,
        active_users_7d,
        resolution_rate_permille,
        failed_batches,
        harnesses,
        projects_list,
        recently_active,
        risky_cases,
    }))
}

async fn list_harness_integrity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminSessionsQuery>,
) -> Result<Json<Vec<HarnessIntegrityReview>>, StatusCode> {
    let _ = require_admin(&state, &headers).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as i32;
    // A native hook heartbeat is expected on a five-turn cadence. A remainder
    // only raises an admin review signal: sessions can end mid-window.
    let rows = sqlx::query(
        "SELECT u.username, p.project_id, p.harness, p.session_id,
                COUNT(*) AS hook_events,
                COUNT(*) FILTER (WHERE p.tampered_request) AS tampered_events
         FROM prompt_events p
         JOIN users u ON u.id = p.user_id
         GROUP BY u.username, p.project_id, p.harness, p.session_id
         ORDER BY MAX(p.occurred_at) DESC
         LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut reviews = Vec::with_capacity(rows.len());
    for row in rows {
        let hook_events: i64 = row
            .try_get("hook_events")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        reviews.push(HarnessIntegrityReview {
            username: row
                .try_get("username")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            project_id: row
                .try_get("project_id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            harness: row
                .try_get("harness")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            session_id: row
                .try_get("session_id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            hook_events,
            cadence_every: 5,
            cadence_remainder: hook_events.rem_euclid(5),
            cadence_anomaly: hook_events.rem_euclid(5) != 0,
            tampered_events: row
                .try_get("tampered_events")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(Json(reviews))
}

// ---- Admin moderation: ban / unban / cooldown ----

async fn require_ultra_admin(state: &AppState, headers: &HeaderMap) -> Result<i64, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query("SELECT id, is_ultra_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    if !row
        .try_get::<bool, _>("is_ultra_admin")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        return Err(StatusCode::FORBIDDEN);
    }
    row.try_get("id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<i64, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let row = sqlx::query("SELECT id, is_admin, is_ultra_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let is_admin: bool =
        row.try_get("is_admin").unwrap_or(false) || row.try_get("is_ultra_admin").unwrap_or(false);
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    row.try_get("id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// Admins can issue a replacement CLI key for an account during support. The
/// plaintext is returned once and the operation is recorded in the audit log.
async fn rotate_user_api_key(
    State(state): State<AppState>,
    Path(target_user_id): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if headers.contains_key(axum::http::header::AUTHORIZATION) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let admin_id = require_admin(&state, &headers).await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
        .bind(target_user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !exists {
        return Err(StatusCode::NOT_FOUND);
    }
    let (token, token_hash) = crate::cli::issue_token();
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("UPDATE api_keys SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL")
        .bind(target_user_id)
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("INSERT INTO api_keys (user_id, token_hash) VALUES ($1, $2)")
        .bind(target_user_id)
        .bind(token_hash.as_slice())
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    audit_mutation(
        &state,
        admin_id,
        "rotate_user_api_key",
        target_user_id,
        &headers,
        serde_json::json!({"reason":"admin_account_support"}),
    )
    .await?;
    Ok(Json(serde_json::json!({
        "api_key": token,
        "message": "New API key issued once; previous active keys were revoked.",
    })))
}

async fn audit_mutation(
    state: &AppState,
    admin_user_id: i64,
    action: &str,
    target_user_id: i64,
    headers: &HeaderMap,
    details: serde_json::Value,
) -> Result<(), StatusCode> {
    let raw_ip = headers
        .get("x-real-ip")
        .and_then(|value| value.to_str().ok())
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(',').next())
                .map(str::trim)
        });
    let ip = raw_ip
        .and_then(|value| value.parse::<std::net::IpAddr>().ok())
        .map(|value| value.to_string());
    let user_agent = headers
        .get("user-agent")
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(512).collect::<String>());
    sqlx::query(
        "INSERT INTO admin_audit_log (admin_user_id, action, target_user_id, details, ip_address, user_agent) VALUES ($1, $2, $3, $4, $5::INET, $6)",
    )
    .bind(admin_user_id)
    .bind(action)
    .bind(target_user_id)
    .bind(details)
    .bind(ip)
    .bind(user_agent)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(())
}

#[derive(Deserialize)]
struct AuditLogQuery {
    after_id: Option<i64>,
    limit: Option<u32>,
    target_user_id: Option<i64>,
}

async fn audit_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AuditLogQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    require_admin(&state, &headers).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as i64;
    let rows = sqlx::query(
        "SELECT l.id, l.action, l.details, l.ip_address::TEXT AS ip_address, l.user_agent,
                l.created_at::TEXT AS created_at, l.admin_user_id, actor.username AS actor_username,
                l.target_user_id, target.username AS target_username
         FROM admin_audit_log l
         LEFT JOIN users actor ON actor.id = l.admin_user_id
         LEFT JOIN users target ON target.id = l.target_user_id
         WHERE l.id < $1 AND ($2::BIGINT IS NULL OR l.target_user_id = $2)
         ORDER BY l.id DESC LIMIT $3",
    )
    .bind(query.after_id.unwrap_or(i64::MAX))
    .bind(query.target_user_id)
    .bind(limit + 1)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let has_more = rows.len() as i64 > limit;
    let entries = rows.into_iter().take(limit as usize).map(|row| {
        Ok(serde_json::json!({
            "id": row.try_get::<i64, _>("id").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "action": row.try_get::<String, _>("action").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "details": row.try_get::<Option<serde_json::Value>, _>("details").unwrap_or(None),
            "ip_address": row.try_get::<Option<String>, _>("ip_address").unwrap_or(None),
            "user_agent": row.try_get::<Option<String>, _>("user_agent").unwrap_or(None),
            "created_at": row.try_get::<String, _>("created_at").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "actor_user_id": row.try_get::<Option<i64>, _>("admin_user_id").unwrap_or(None),
            "actor_username": row.try_get::<Option<String>, _>("actor_username").unwrap_or(None),
            "target_user_id": row.try_get::<Option<i64>, _>("target_user_id").unwrap_or(None),
            "target_username": row.try_get::<Option<String>, _>("target_username").unwrap_or(None),
        }))
    }).collect::<Result<Vec<_>, StatusCode>>()?;
    let next_after_id = if has_more {
        entries
            .last()
            .and_then(|entry| entry.get("id"))
            .and_then(serde_json::Value::as_i64)
    } else {
        None
    };
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(serde_json::json!({"entries": entries, "next_after_id": next_after_id})),
    ))
}

async fn set_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<AdminBody>,
) -> Result<Json<AdminUser>, StatusCode> {
    let admin_user_id = require_ultra_admin(&state, &headers).await?;
    let row = sqlx::query(
        "UPDATE users SET is_admin = $2 WHERE id = $1
         AND ($2 = TRUE OR is_admin = FALSE OR (SELECT COUNT(*) FROM users WHERE is_admin = TRUE) > 1)
         RETURNING id, username, is_admin, is_ultra_admin, display_name, email, slack_id, avatar_url, country_code, profile_public, leaderboard_opt_out",
    )
    .bind(id)
    .bind(body.is_admin)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    audit_mutation(
        &state,
        admin_user_id,
        if body.is_admin {
            "grant_admin"
        } else {
            "revoke_admin"
        },
        id,
        &headers,
        serde_json::json!({ "is_admin": body.is_admin }),
    )
    .await?;
    Ok(Json(AdminUser {
        id: row
            .try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        username: row
            .try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        is_admin: row
            .try_get("is_admin")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        is_ultra_admin: row.try_get("is_ultra_admin").unwrap_or(false),
        display_name: row.try_get("display_name").ok(),
        email: row.try_get("email").ok(),
        slack_id: row.try_get("slack_id").ok(),
        avatar_url: row.try_get("avatar_url").ok(),
        country_code: row.try_get("country_code").ok(),
        profile_public: row.try_get("profile_public").unwrap_or(true),
        leaderboard_opt_out: row.try_get("leaderboard_opt_out").unwrap_or(false),
        projects: 0,
        episodes: 0,
        credited_seconds: 0,
        ysws_programs: Vec::new(),
    }))
}

async fn ban_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<BanBody>,
) -> Result<StatusCode, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;

    let until = body
        .until
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    let row = sqlx::query(
        "UPDATE users \
         SET banned = TRUE, banned_until = $2 \
         WHERE id = $1 AND is_admin = FALSE \
         RETURNING id",
    )
    .bind(id)
    .bind(until.clone())
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if row.is_none() {
        return Err(StatusCode::CONFLICT);
    }

    audit_mutation(
        &state,
        admin_user_id,
        "ban",
        id,
        &headers,
        serde_json::json!({"until": until}),
    )
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn unban_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;

    let row = sqlx::query(
        "UPDATE users \
         SET banned = FALSE, banned_until = NULL \
         WHERE id = $1 AND is_admin = FALSE \
         RETURNING id",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if row.is_none() {
        return Err(StatusCode::CONFLICT);
    }

    audit_mutation(
        &state,
        admin_user_id,
        "unban",
        id,
        &headers,
        serde_json::json!({}),
    )
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn shadow_ban_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;
    let row = sqlx::query(
        "UPDATE users SET shadow_banned = TRUE WHERE id = $1 AND is_admin = FALSE RETURNING id",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if row.is_none() {
        return Err(StatusCode::CONFLICT);
    }
    audit_mutation(
        &state,
        admin_user_id,
        "shadow_ban",
        id,
        &headers,
        serde_json::json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unshadow_user(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;
    let row = sqlx::query(
        "UPDATE users SET shadow_banned = FALSE WHERE id = $1 AND is_admin = FALSE RETURNING id",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if row.is_none() {
        return Err(StatusCode::CONFLICT);
    }
    audit_mutation(
        &state,
        admin_user_id,
        "unshadow",
        id,
        &headers,
        serde_json::json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct CooldownBody {
    until: String, // ISO-8601 timestamp
}

async fn set_cooldown(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<CooldownBody>,
) -> Result<StatusCode, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;

    let row = sqlx::query(
        "UPDATE users \
         SET cooldown_until = $2 \
         WHERE id = $1 AND is_admin = FALSE \
         RETURNING id",
    )
    .bind(id)
    .bind(body.until.clone())
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if row.is_none() {
        return Err(StatusCode::CONFLICT);
    }

    audit_mutation(
        &state,
        admin_user_id,
        "set_cooldown",
        id,
        &headers,
        serde_json::json!({"until": body.until}),
    )
    .await?;

    Ok(StatusCode::NO_CONTENT)
}

async fn ban_hardware(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<HardwareBanBody>,
) -> Result<StatusCode, StatusCode> {
    set_hardware_ban(&state, &headers, body, true).await
}

async fn unban_hardware(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<HardwareBanBody>,
) -> Result<StatusCode, StatusCode> {
    set_hardware_ban(&state, &headers, body, false).await
}

async fn set_hardware_ban(
    state: &AppState,
    headers: &HeaderMap,
    body: HardwareBanBody,
    banned: bool,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(state, headers).await?;
    let hash = body.sha256_hash.trim().to_ascii_lowercase();
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let target: Option<i64> = sqlx::query_scalar(
        "SELECT user_id FROM hardware_fingerprints WHERE sha256_hash = $1 ORDER BY last_seen_at DESC LIMIT 1",
    ).bind(&hash).fetch_optional(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if banned && target.is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    let changed = if banned {
        sqlx::query("INSERT INTO hardware_bans (sha256_hash, banned_by) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(&hash).bind(admin_id).execute(&mut *tx).await
    } else {
        sqlx::query("DELETE FROM hardware_bans WHERE sha256_hash = $1")
            .bind(&hash).execute(&mut *tx).await
    }.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if changed.rows_affected() > 0 {
        let action = if banned {
            "ban_hardware"
        } else {
            "unban_hardware"
        };
        sqlx::query("INSERT INTO admin_audit_log (admin_user_id, action, target_user_id) VALUES ($1, $2, $3)")
            .bind(admin_id).bind(format!("{action}:{hash}")).bind(target.unwrap_or(admin_id))
            .execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminSessionsQuery>,
) -> Result<Json<Vec<SessionReview>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // Verify admin role server-side — never trust client flags.
    let row = sqlx::query("SELECT is_admin, is_ultra_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let is_admin: bool =
        row.try_get("is_admin").unwrap_or(false) || row.try_get("is_ultra_admin").unwrap_or(false);
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }

    let limit = query.limit.unwrap_or(50).clamp(1, 500) as i32;

    // Real session time = elapsed between first and last validated event per
    // user per day. Reported time = sum of heartbeat `time` values. Delta is a
    // fraud-review signal only.
    let rows = sqlx::query(
        "WITH event_sessions AS (
            SELECT
                user_id,
                to_char(DATE(occurred_at), 'YYYY-MM-DD') AS day,
                MIN(occurred_at) AS start_time,
                MAX(occurred_at) AS end_time,
                COUNT(*) AS event_count
            FROM events
            GROUP BY user_id, DATE(occurred_at)
        ),
        reported AS (
            SELECT
                user_id,
                to_char(DATE(to_timestamp(time)), 'YYYY-MM-DD') AS day,
                MAX(time) - MIN(time) AS reported_seconds
            FROM heartbeats
            GROUP BY user_id, DATE(to_timestamp(time))
        )
        SELECT
            e.user_id,
            u.username,
            e.day,
            EXTRACT(EPOCH FROM (e.end_time - e.start_time)) AS real_seconds,
            r.reported_seconds,
            (EXTRACT(EPOCH FROM (e.end_time - e.start_time)) - COALESCE(r.reported_seconds, 0)) AS delta_seconds,
            e.event_count
        FROM event_sessions e
        LEFT JOIN reported r
            ON e.user_id = r.user_id AND e.day = r.day
        JOIN users u ON u.id = e.user_id
        ORDER BY e.day DESC, e.user_id
        LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut entries = Vec::with_capacity(rows.len());
    for row in rows {
        entries.push(SessionReview {
            session_key: format!(
                "{}:{}",
                row.try_get::<i64, _>("user_id")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                row.try_get::<String, _>("day")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            ),
            user_id: row
                .try_get("user_id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            username: row
                .try_get("username")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            day: row
                .try_get("day")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            real_seconds: row
                .try_get("real_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            reported_seconds: row.try_get("reported_seconds").ok(),
            delta_seconds: row.try_get("delta_seconds").ok(),
            event_count: row
                .try_get("event_count")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            status: "unreviewed",
            evidence: format!(
                "/profile/{}",
                row.try_get::<String, _>("username")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            ),
        });
    }

    Ok(Json(entries))
}

// ---- Admin user search ----

async fn list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminUsersQuery>,
) -> Result<Json<Vec<AdminUser>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    // Verify admin role server-side — never trust client flags.
    let row = sqlx::query("SELECT is_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let is_admin: bool = row
        .try_get("is_admin")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }

    let limit = query.limit.unwrap_or(50).clamp(1, 500) as i32;
    let q = query
        .q
        .map(|v| format!("%{}%", v))
        .unwrap_or("%".to_string());

    // Projects and episodes are aggregated in separate CTEs to avoid the
    // project x episode fanout that joining both to users in one query would
    // cause (COUNT/SUM over the Cartesian product would over-count).
    let rows = sqlx::query(
        "WITH pc AS (
             SELECT owner_id, COUNT(*)::BIGINT AS projects
             FROM projects WHERE deleted_at IS NULL GROUP BY owner_id
         ),
         ep AS (
             SELECT user_id,
                    COUNT(*)::BIGINT AS episodes,
                    COALESCE(SUM(LEAST(credited_seconds, human_edit_seconds)), 0)::BIGINT AS credited_seconds
             FROM productive_episodes GROUP BY user_id
         )
         SELECT u.id, u.username, u.is_admin, u.is_ultra_admin, u.display_name, u.email, u.slack_id, u.avatar_url, \
                 u.country_code, u.profile_public, u.leaderboard_opt_out, \
                 COALESCE(pc.projects, 0) AS projects, \
                 COALESCE(ep.episodes, 0) AS episodes, \
                 COALESCE(ep.credited_seconds, 0) AS credited_seconds, \
                 COALESCE((SELECT array_agg(DISTINCT yp.name ORDER BY yp.name) \
                           FROM projects pr JOIN ysws_programs yp ON yp.id = pr.ysws_program_id \
                           WHERE pr.owner_id = u.id AND pr.deleted_at IS NULL), ARRAY[]::TEXT[]) AS ysws_programs \
         FROM users u \
         LEFT JOIN pc ON pc.owner_id = u.id \
         LEFT JOIN ep ON ep.user_id = u.id \
         WHERE u.username ILIKE $1 OR u.display_name ILIKE $1 \
         ORDER BY u.username ASC \
         LIMIT $2",
    )
    .bind(q)
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(AdminUser {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            username: row
                .try_get("username")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            is_admin: row
                .try_get("is_admin")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            is_ultra_admin: row.try_get("is_ultra_admin").unwrap_or(false),
            display_name: row.try_get("display_name").ok(),
            email: row.try_get("email").ok(),
            slack_id: row.try_get("slack_id").ok(),
            avatar_url: row.try_get("avatar_url").ok(),
            country_code: row.try_get("country_code").ok(),
            profile_public: row.try_get("profile_public").unwrap_or(true),
            leaderboard_opt_out: row.try_get("leaderboard_opt_out").unwrap_or(false),
            projects: row.try_get("projects").unwrap_or(0),
            episodes: row.try_get("episodes").unwrap_or(0),
            credited_seconds: row.try_get("credited_seconds").unwrap_or(0),
            ysws_programs: row.try_get("ysws_programs").unwrap_or_default(),
        });
    }
    Ok(Json(out))
}

async fn get_user_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let admin_user_id = require_admin(&state, &headers).await?;

    let user_row = sqlx::query(
        "SELECT username, display_name, avatar_url, country_code, profile_public \
         FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    audit_mutation(
        &state,
        admin_user_id,
        "open_user_account",
        id,
        &headers,
        serde_json::json!({ "view": "admin account review", "mode": "read-only user workspace" }),
    )
    .await?;

    let username: String = user_row
        .try_get("username")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let display_name: Option<String> = user_row.try_get("display_name").ok();
    let avatar_url: Option<String> = user_row.try_get("avatar_url").ok();
    let country_code: Option<String> = user_row.try_get("country_code").ok();
    let profile_public: bool = user_row.try_get("profile_public").unwrap_or(true);

    let project_rows = sqlx::query(
        "SELECT p.id, p.name, r.remote_url, r.public, r.head_sha, \
                COUNT(e.id)::BIGINT AS episodes, \
                    COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds \
         FROM projects p \
         LEFT JOIN repositories r ON r.project_id = p.id \
         LEFT JOIN productive_episodes e ON e.project_id = p.id \
         WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
         GROUP BY p.id, p.name, r.remote_url, r.public, r.head_sha \
         ORDER BY credited_seconds DESC, p.name ASC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let projects: Vec<serde_json::Value> = project_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.try_get::<i64, _>("id").unwrap_or_default().to_string(),
                "name": r.try_get::<String, _>("name").unwrap_or_default(),
                "remote_url": r.try_get::<Option<String>, _>("remote_url").unwrap_or(None),
                "github_public": r.try_get::<Option<bool>, _>("public").unwrap_or(None),
                "head_sha": r.try_get::<Option<String>, _>("head_sha").unwrap_or(None),
                "episodes": r.try_get::<i64, _>("episodes").unwrap_or(0),
                "credited_seconds": r.try_get::<i64, _>("credited_seconds").unwrap_or(0),
            })
        })
        .collect();

    let episode_rows = sqlx::query(
        "SELECT id, COALESCE(batch_id, '') AS batch_id, project_id, session_key, harness, \
                EXTRACT(EPOCH FROM started_at)::BIGINT * 1000 AS started_at, \
                EXTRACT(EPOCH FROM ended_at)::BIGINT * 1000 AS ended_at, \
                attempts, CASE WHEN resolved THEN 1 ELSE 0 END AS resolved, \
                LEAST(credited_seconds, human_edit_seconds) AS credited_seconds, outcome_factor_permille, human_edit_seconds, agent_edit_seconds, \
                signatures::TEXT AS signatures_json, \
                jsonb_array_length(files_touched)::BIGINT AS files_touched_count, \
                evidence_ids::TEXT AS evidence_ids_json, \
                formula_version, \
                'archived' AS batch_status, \
                0::BIGINT AS batch_bytes, \
                EXTRACT(EPOCH FROM created_at)::BIGINT * 1000 AS batch_received_at \
         FROM productive_episodes \
         WHERE user_id = $1 \
         ORDER BY started_at DESC \
         LIMIT 100",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let episodes: Vec<serde_json::Value> = episode_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.try_get::<i64, _>("id").unwrap_or_default().to_string(),
                "batch_id": r.try_get::<String, _>("batch_id").unwrap_or_default(),
                "project_id": r.try_get::<i64, _>("project_id").unwrap_or_default().to_string(),
                "session_key": r.try_get::<String, _>("session_key").unwrap_or_default(),
                "harness": r.try_get::<Option<String>, _>("harness").unwrap_or(None),
                "started_at": r.try_get::<i64, _>("started_at").unwrap_or(0),
                "ended_at": r.try_get::<i64, _>("ended_at").unwrap_or(0),
                "attempts": r.try_get::<i32, _>("attempts").unwrap_or(1),
                "resolved": r.try_get::<i32, _>("resolved").unwrap_or(0),
                "claimed_seconds": r.try_get::<i64, _>("credited_seconds").unwrap_or(0),
                "credited_seconds": r.try_get::<i64, _>("credited_seconds").unwrap_or(0),
                "outcome_factor_permille": r.try_get::<i32, _>("outcome_factor_permille").unwrap_or(1000),
                "human_edit_seconds": r.try_get::<i64, _>("human_edit_seconds").unwrap_or(0),
                "agent_edit_seconds": r.try_get::<i64, _>("agent_edit_seconds").unwrap_or(0),
                "signatures_json": r.try_get::<String, _>("signatures_json").unwrap_or_else(|_| "[]".into()),
                "files_touched_count": r
                    .try_get::<i64, _>("files_touched_count")
                    .unwrap_or(0),
                "evidence_ids_json": r.try_get::<String, _>("evidence_ids_json").unwrap_or_else(|_| "[]".into()),
                "formula_version": r.try_get::<i32, _>("formula_version").unwrap_or(1),
                "batch_status": r.try_get::<String, _>("batch_status").unwrap_or_else(|_| "archived".into()),
                "batch_bytes": r.try_get::<i64, _>("batch_bytes").unwrap_or(0),
                "batch_received_at": r.try_get::<i64, _>("batch_received_at").unwrap_or(0),
            })
        })
        .collect();

    let commit_rows = sqlx::query(
        "SELECT c.sha, c.tree_hash, c.files_changed, c.lines_added, c.lines_deleted, \
                EXTRACT(EPOCH FROM c.committed_at)::BIGINT * 1000 AS committed_at, \
                EXTRACT(EPOCH FROM c.github_observed_at)::BIGINT * 1000 AS github_observed_at, \
                r.remote_owner, r.remote_name, r.public, \
                s.outcome_factor_permille, s.github_gate_reason, \
                EXTRACT(EPOCH FROM s.submitted_at)::BIGINT * 1000 AS submitted_at \
         FROM commits c \
         JOIN repositories r ON r.id = c.repository_id \
         LEFT JOIN submissions s ON s.commit_sha = c.sha AND s.user_id = c.user_id AND s.project_id = r.project_id \
         WHERE c.user_id = $1 \
         ORDER BY c.committed_at DESC NULLS LAST, c.sha DESC \
         LIMIT 100",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let commits: Vec<serde_json::Value> = commit_rows
        .into_iter()
        .map(|row| {
            let owner = row.try_get::<String, _>("remote_owner").unwrap_or_default();
            let name = row.try_get::<String, _>("remote_name").unwrap_or_default();
            let sha = row.try_get::<String, _>("sha").unwrap_or_default();
            serde_json::json!({
                "sha": sha,
                "tree_hash": row.try_get::<String, _>("tree_hash").unwrap_or_default(),
                "repository": format!("{owner}/{name}"),
                "github_url": format!("https://github.com/{owner}/{name}/commit/{sha}"),
                "github_public": row.try_get::<Option<bool>, _>("public").unwrap_or(None),
                "claimed_committed_at": row.try_get::<Option<i64>, _>("committed_at").unwrap_or(None),
                "github_observed_at": row.try_get::<Option<i64>, _>("github_observed_at").unwrap_or(None),
                "submitted_at": row.try_get::<Option<i64>, _>("submitted_at").unwrap_or(None),
                "files_changed": row.try_get::<i32, _>("files_changed").unwrap_or(0),
                "lines_added": row.try_get::<i32, _>("lines_added").unwrap_or(0),
                "lines_deleted": row.try_get::<i32, _>("lines_deleted").unwrap_or(0),
                "outcome_factor_permille": row.try_get::<Option<i32>, _>("outcome_factor_permille").unwrap_or(None),
                "github_gate_reason": row.try_get::<Option<String>, _>("github_gate_reason").unwrap_or(None),
            })
        })
        .collect();

    let installation_rows =
        sqlx::query("SELECT id FROM api_keys WHERE user_id = $1 AND revoked_at IS NULL")
            .bind(id)
            .fetch_all(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let installations: Vec<serde_json::Value> = installation_rows
        .into_iter()
        .map(|r| {
            serde_json::json!({
                "id": r.try_get::<i64, _>("id").unwrap_or_default().to_string(),
            })
        })
        .collect();

    let hardware_rows = sqlx::query(
        "SELECT f.kind, f.sha256_hash, b.sha256_hash IS NOT NULL AS banned, f.last_seen_at::text AS last_seen_at FROM hardware_fingerprints f LEFT JOIN hardware_bans b USING (sha256_hash) WHERE f.user_id = $1 ORDER BY f.kind, f.last_seen_at DESC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let hardware_hashes: Vec<serde_json::Value> = hardware_rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "kind": row.try_get::<String, _>("kind").unwrap_or_default(),
                "sha256_hash": row.try_get::<String, _>("sha256_hash").unwrap_or_default(),
                "banned": row.try_get::<bool, _>("banned").unwrap_or_default(),
                "last_seen_at": row.try_get::<String, _>("last_seen_at").ok(),
            })
        })
        .collect();

    Ok(Json(serde_json::json!({
        "username": username,
        "display_name": display_name,
        "avatar_url": avatar_url,
        "country_code": country_code,
        "profile_public": profile_public,
        "projects": projects,
        "episodes": episodes,
        "commits": commits,
        "installations": installations,
        "hardware_hashes": hardware_hashes,
    })))
}

// ---- Admin: projects for a specific user ----

async fn user_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Vec<AdminProject>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let row = sqlx::query("SELECT is_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let is_admin: bool = row
        .try_get("is_admin")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }

    let rows = sqlx::query(
        "SELECT p.id, p.name, \
                 COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
                 COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
                 COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
                 to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active \
          FROM projects p \
          LEFT JOIN rollups r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 \
          GROUP BY p.id, p.name \
          ORDER BY total_seconds DESC, p.name ASC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(AdminProject {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            name: row
                .try_get("name")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            total_seconds: row
                .try_get::<i64, _>("total_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get::<i64, _>("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_seconds: row
                .try_get::<i64, _>("agent_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            last_active: row
                .try_get::<Option<String>, _>("last_active")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(Json(out))
}

// ---- Admin: activity log (recent events) ----

async fn list_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AdminActivityQuery>,
) -> Result<Json<Vec<AdminActivity>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let row = sqlx::query("SELECT is_admin FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let is_admin: bool = row
        .try_get("is_admin")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }

    let limit = query.limit.unwrap_or(100).clamp(1, 1000) as i32;

    let rows = sqlx::query(
        "SELECT e.id, u.username, (e.payload->>'kind') AS kind, \
                 to_char(e.occurred_at, 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS occurred_at, \
                 e.payload \
          FROM events e \
          JOIN users u ON u.id = e.user_id \
          ORDER BY e.occurred_at DESC \
          LIMIT $1",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let payload: serde_json::Value = row
            .try_get("payload")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let authorship = payload
            .get("role")
            .and_then(serde_json::Value::as_str)
            .map(|role| match role {
                "Human" => "human".to_string(),
                "Agent" => "agent".to_string(),
                _ => "unknown".to_string(),
            });
        out.push(AdminActivity {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            username: row
                .try_get("username")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            kind: row
                .try_get("kind")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            occurred_at: row
                .try_get("occurred_at")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            payload,
            authorship,
        });
    }
    Ok(Json(out))
}

async fn user_feedback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<impl IntoResponse, StatusCode> {
    require_admin(&state, &headers).await?;
    let feedback = crate::modules::dashboard::load_user_feedback(&state, id).await?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(feedback),
    ))
}

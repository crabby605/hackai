#![forbid(unsafe_code)]

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::collections::HashMap;

use super::harnesses::harness_label;
use crate::{AppState, get_user_id};

const SECONDS_PER_DAY: i64 = 86_400;

#[derive(Serialize)]
pub struct DashboardStats {
    pub hours_per_day: u64,
    pub credited_seconds: i64,
    pub human_ratio_permille: u16,
    pub agent_ratio_permille: u16,
    pub struggle_episodes: u32,
    pub mean_pesdo: Option<u16>,
    pub habit_breakdown: Option<HabitBreakdown>,
}

#[derive(Serialize)]
pub struct HabitBreakdown {
    pub contextless_yelling_permille: u16,
    pub oneshotting_permille: u16,
    pub side_by_side_permille: u16,
    pub productive_permille: u16,
    pub total_episodes: u32,
}

#[derive(Serialize)]
pub struct DashboardInsights {
    pub most_used_harness: Option<String>,
    pub primary_language: Option<String>,
    pub most_active_day: Option<String>,
    pub pesdo_score_permille: Option<i64>,
    pub outcome_factor_permille: Option<i64>,
}

/// One privacy-safe, nullable dashboard payload. Values are aggregates or
/// explicit opt-in feedback; raw prompts, transcript content, paths, and tool
/// output are intentionally absent.
#[derive(Serialize)]
pub struct DashboardSnapshot {
    pub last_sync_at: Option<String>,
    pub sync_status: String,
    pub total_human_seconds: i64,
    pub total_agent_seconds: i64,
    pub prompt_count: i64,
    pub prompt_slop_permille: Option<i64>,
    pub activity_seconds: ActivitySeconds,
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub subagent_calls: i64,
    pub feedback: Vec<UserFeedback>,
    pub projects: Vec<ProjectSnapshot>,
}

#[derive(Serialize)]
pub struct ActivitySeconds {
    pub writing: i64,
    pub reading: i64,
    pub waiting: i64,
}

#[derive(Serialize)]
pub struct UserFeedback {
    pub project_id: String,
    pub project_name: String,
    pub recorded_at: String,
    pub feedback: String,
    pub annotation_label: Option<String>,
    pub episode_id: Option<String>,
}

#[derive(Serialize)]
pub struct ProjectSnapshot {
    pub id: i64,
    pub name: String,
    pub episode_count: i64,
    pub credited_seconds: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub last_active: Option<String>,
}

#[derive(Deserialize)]
pub struct DashboardUsageQuery {
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    timezone_offset_minutes: Option<i32>,
    user_id: Option<i64>,
}

#[derive(Serialize)]
pub struct DashboardUsage {
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub pending_review_seconds: i64,
    pub session_count: i64,
    pub prompt_count: i64,
    pub hacker_score_permille: Option<i64>,
    pub main_language: Option<String>,
    pub auxiliary_languages: Vec<String>,
    pub days: Vec<UsageDay>,
    pub hours: Vec<UsageHour>,
    pub sessions: Vec<UsageSession>,
    pub harnesses: Vec<HarnessUsage>,
    pub projects: Vec<ProjectUsage>,
    pub comparison: SessionComparison,
}

#[derive(Serialize)]
pub struct SessionComparison {
    pub latest: Option<ComparisonSession>,
    pub previous: Option<ComparisonSession>,
}

#[derive(Clone, Serialize)]
pub struct ComparisonSession {
    pub id: String,
    pub title: String,
    pub harness: String,
    pub started_at: String,
    pub human_seconds: i64,
    pub credited_seconds: i64,
    pub attempts: i32,
    pub resolved: bool,
    pub hacker_score_permille: Option<i32>,
}

#[derive(Serialize)]
pub struct UsageDay {
    pub day: String,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub pending_review_seconds: i64,
}

#[derive(Serialize)]
pub struct UsageHour {
    pub hour: String,
    /// Counted as distinct active heartbeat minutes; this is an activity
    /// distribution signal, separate from credited session time.
    pub active_minutes: i64,
}

#[derive(Serialize)]
pub struct UsageSession {
    pub id: String,
    pub project: String,
    pub title: String,
    pub harness: String,
    pub started_at: String,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub pending_review_seconds: i64,
    pub pre_init_review_status: String,
    pub hacker_score_permille: Option<i32>,
}

#[derive(Serialize)]
pub struct HarnessUsage {
    pub harness: String,
    pub credited_seconds: i64,
    pub session_count: i64,
}

#[derive(Serialize)]
pub struct ProjectUsage {
    pub id: i64,
    pub name: String,
    pub credited_seconds: i64,
    pub session_count: i64,
    pub hacker_score_permille: Option<i64>,
    pub main_language: Option<String>,
    pub auxiliary_languages: Vec<String>,
}

pub async fn dashboard_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<DashboardStats>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let since = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64)
        .saturating_sub(SECONDS_PER_DAY);

    // All last-24h stats are derived from productive_episodes (not raw events).
    let row = sqlx::query(
        "SELECT \
             COALESCE(SUM(human_edit_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(agent_edit_seconds), 0)::BIGINT AS agent_seconds, \
             COALESCE(SUM(LEAST(credited_seconds, human_edit_seconds)), 0)::BIGINT AS credited_seconds, \
             COUNT(*) FILTER (WHERE attempts > 1)::BIGINT AS struggle_episodes, \
             COUNT(*)::BIGINT AS total_episodes, \
             (SUM(pesdo_score_permille::numeric * GREATEST(attempts, 1)) FILTER (WHERE (pesdo_score_permille <> 0 OR attempts > 0 OR human_edit_seconds > 0)) / NULLIF(SUM(GREATEST(attempts, 1)) FILTER (WHERE pesdo_score_permille IS NOT NULL AND (pesdo_score_permille <> 0 OR attempts > 0 OR human_edit_seconds > 0)), 0))::FLOAT8 AS mean_pesdo \
         FROM productive_episodes \
         WHERE user_id = $1 AND started_at > to_timestamp($2)",
    )
    .bind(user_id)
    .bind(since as f64)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let human_seconds: i64 = row.try_get("human_seconds").unwrap_or(0);
    let agent_seconds: i64 = row.try_get("agent_seconds").unwrap_or(0);
    let credited_seconds: i64 = row.try_get("credited_seconds").unwrap_or(0);
    let struggle_episodes: i64 = row.try_get("struggle_episodes").unwrap_or(0);

    let total = human_seconds.saturating_add(agent_seconds);
    let human_ratio = human_seconds
        .checked_mul(1000)
        .and_then(|value| value.checked_div(total))
        .unwrap_or(0) as u16;
    let agent_ratio = if total == 0 {
        0
    } else {
        1000u16.saturating_sub(human_ratio)
    };

    let mean_pesdo: Option<f64> = row.try_get("mean_pesdo").ok().flatten();
    let mean_pesdo = mean_pesdo.map(|m| m as u16);

    // Habit labels are not stored on productive_episodes, so habit metrics are
    // reported as unavailable rather than fabricated from a nonexistent column.
    let habit_breakdown: Option<HabitBreakdown> = None;

    Ok(Json(DashboardStats {
        hours_per_day: credited_seconds.checked_div(3600).unwrap_or(0) as u64,
        credited_seconds,
        human_ratio_permille: human_ratio,
        agent_ratio_permille: agent_ratio,
        struggle_episodes: struggle_episodes as u32,
        mean_pesdo,
        habit_breakdown,
    }))
}

async fn first_text(
    db: &sqlx::Pool<sqlx::Postgres>,
    user_id: i64,
    sql: &'static str,
) -> Result<Option<String>, StatusCode> {
    Ok(sqlx::query(sql)
        .bind(user_id)
        .fetch_optional(db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .and_then(|r| r.try_get("value").ok()))
}

async fn first_i64(
    db: &sqlx::Pool<sqlx::Postgres>,
    user_id: i64,
    sql: &'static str,
) -> Result<Option<i64>, StatusCode> {
    Ok(sqlx::query(sql)
        .bind(user_id)
        .fetch_optional(db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .and_then(|r| r.try_get::<i64, _>("value").ok()))
}

pub async fn dashboard_insights(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<DashboardInsights>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let most_used_harness = first_text(&state.db, user_id,
        "SELECT harness AS value FROM productive_episodes WHERE user_id = $1 AND harness IS NOT NULL AND harness <> '' GROUP BY value ORDER BY COUNT(*) DESC, value ASC LIMIT 1")
        .await?;
    let primary_language = first_text(&state.db, user_id,
        "SELECT language AS value FROM heartbeats WHERE user_id = $1 AND language IS NOT NULL AND language <> '' GROUP BY value ORDER BY COUNT(*) DESC, value ASC LIMIT 1")
        .await?;
    let most_active_day = first_text(&state.db, user_id,
        "SELECT to_char(day, 'YYYY-MM-DD') AS value FROM project_activity_days WHERE user_id = $1 GROUP BY day ORDER BY SUM(credited_seconds) DESC, day DESC LIMIT 1")
        .await?;
    let pesdo_score_permille = first_i64(&state.db, user_id,
        "SELECT pesdo_score_permille AS value FROM productive_episodes WHERE user_id = $1 AND pesdo_score_permille IS NOT NULL ORDER BY started_at DESC LIMIT 1")
        .await?;
    let outcome_factor_permille = first_i64(&state.db, user_id,
        "SELECT outcome_factor_permille AS value FROM productive_episodes WHERE user_id = $1 ORDER BY started_at DESC LIMIT 1")
        .await?;

    Ok(Json(DashboardInsights {
        most_used_harness,
        primary_language,
        most_active_day,
        pesdo_score_permille,
        outcome_factor_permille,
    }))
}

pub async fn dashboard_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<DashboardSnapshot>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let totals = sqlx::query(
        "SELECT COALESCE(SUM(human_edit_seconds), 0)::BIGINT AS human_seconds, \
                COALESCE(SUM(agent_edit_seconds), 0)::BIGINT AS agent_seconds, \
                COALESCE(SUM(CASE WHEN jsonb_typeof(activity_seconds) = 'object' AND COALESCE(activity_seconds ->> 'writing', '') ~ '^[0-9]{1,18}$' THEN (activity_seconds ->> 'writing')::BIGINT ELSE 0 END), 0)::BIGINT AS writing_seconds, \
                COALESCE(SUM(CASE WHEN jsonb_typeof(activity_seconds) = 'object' AND COALESCE(activity_seconds ->> 'reading', '') ~ '^[0-9]{1,18}$' THEN (activity_seconds ->> 'reading')::BIGINT ELSE 0 END), 0)::BIGINT AS reading_seconds, \
                COALESCE(SUM(CASE WHEN jsonb_typeof(activity_seconds) = 'object' AND COALESCE(activity_seconds ->> 'waiting', '') ~ '^[0-9]{1,18}$' THEN (activity_seconds ->> 'waiting')::BIGINT ELSE 0 END), 0)::BIGINT AS waiting_seconds \
         FROM productive_episodes WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let human_seconds = totals.try_get("human_seconds").unwrap_or(0);
    let agent_seconds = totals.try_get("agent_seconds").unwrap_or(0);
    let activity_seconds = ActivitySeconds {
        writing: totals.try_get("writing_seconds").unwrap_or(0),
        reading: totals.try_get("reading_seconds").unwrap_or(0),
        waiting: totals.try_get("waiting_seconds").unwrap_or(0),
    };
    let (prompt_count, prompt_slop_permille) = sqlx::query_as::<_, (i64, Option<i64>)>(
        "SELECT COALESCE(SUM(m.prompt_count), 0)::BIGINT, \
                ROUND(SUM(m.slop_sum_permille) / NULLIF(SUM(m.prompt_count), 0))::BIGINT \
         FROM prompt_metrics m JOIN projects p ON p.id = m.project_id \
         WHERE m.user_id = $1 AND p.deleted_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let last_sync_at = sqlx::query_scalar::<_, Option<String>>(
        "SELECT to_char(MAX(created_at), 'YYYY-MM-DD\"T\"HH24:MI:SSOF') FROM processed_batches WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let (input_tokens, output_tokens) = sqlx::query_as::<_, (Option<i64>, Option<i64>)>(
        "SELECT SUM(t.input_tokens)::BIGINT, SUM(t.output_tokens)::BIGINT
         FROM session_token_usage t JOIN projects p ON p.id = t.project_id
         WHERE t.user_id = $1 AND p.deleted_at IS NULL",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let subagent_calls = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM harness_events h
         JOIN projects p ON p.id = h.project_id
         WHERE h.user_id = $1 AND p.deleted_at IS NULL
           AND h.tool_category = 'subagent' AND h.outcome = 'observed'
           AND h.event IN ('post-tool', 'tool-after', 'subagent-stop')",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let feedback = load_user_feedback(&state, user_id).await?;

    let project_rows = sqlx::query(
        "SELECT p.id, p.name, COUNT(e.id)::BIGINT AS episode_count, \
                COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds, \
                COALESCE(SUM(e.human_edit_seconds), 0)::BIGINT AS human_seconds, \
                COALESCE(SUM(e.agent_edit_seconds), 0)::BIGINT AS agent_seconds, \
                to_char(MAX(e.ended_at), 'YYYY-MM-DD\"T\"HH24:MI:SSOF') AS last_active \
         FROM projects p LEFT JOIN productive_episodes e ON e.project_id = p.id \
         WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
         GROUP BY p.id, p.name ORDER BY MAX(e.ended_at) DESC NULLS LAST, p.name ASC",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let projects = project_rows
        .into_iter()
        .filter_map(|row| {
            Some(ProjectSnapshot {
                id: row.try_get("id").ok()?,
                name: row.try_get("name").ok()?,
                episode_count: row.try_get("episode_count").ok()?,
                credited_seconds: row.try_get("credited_seconds").ok()?,
                human_seconds: row.try_get("human_seconds").ok()?,
                agent_seconds: row.try_get("agent_seconds").ok()?,
                last_active: row.try_get("last_active").ok().flatten(),
            })
        })
        .collect();

    Ok(Json(DashboardSnapshot {
        sync_status: if last_sync_at.is_some() {
            "synced"
        } else {
            "waiting_for_first_sync"
        }
        .to_owned(),
        last_sync_at,
        total_human_seconds: human_seconds,
        total_agent_seconds: agent_seconds,
        prompt_count,
        prompt_slop_permille,
        activity_seconds,
        input_tokens,
        output_tokens,
        subagent_calls,
        feedback,
        projects,
    }))
}

pub async fn dashboard_usage(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(range): Query<DashboardUsageQuery>,
) -> Result<Json<DashboardUsage>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let authenticated_user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let user_id = if let Some(target_user_id) = range.user_id {
        let is_admin: bool = sqlx::query_scalar("SELECT is_admin FROM users WHERE id = $1")
            .bind(authenticated_user_id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !is_admin {
            return Err(StatusCode::FORBIDDEN);
        }
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE id = $1)")
            .bind(target_user_id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !exists {
            return Err(StatusCode::NOT_FOUND);
        }
        target_user_id
    } else {
        authenticated_user_id
    };
    if range.from_ms.is_some() != range.to_ms.is_some()
        || range.from_ms.zip(range.to_ms).is_some_and(|(from, to)| {
            from < 0
                || from >= to
                || to.saturating_sub(from) > (366 * SECONDS_PER_DAY + 2 * 60 * 60) * 1000
        })
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let from_ms = range.from_ms;
    let to_ms = range.to_ms;
    let timezone_offset_minutes = range.timezone_offset_minutes.unwrap_or(0);
    if !(-840..=840).contains(&timezone_offset_minutes) {
        return Err(StatusCode::BAD_REQUEST);
    }

    // Keep every aggregate on the same database snapshot while CLI syncs write.
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let totals = sqlx::query(
        "SELECT COALESCE(SUM(human_edit_seconds), 0)::BIGINT AS human_seconds,
                COALESCE(SUM(agent_edit_seconds), 0)::BIGINT AS agent_seconds,
                COALESCE(SUM(LEAST(credited_seconds, human_edit_seconds)), 0)::BIGINT AS credited_seconds,
                COALESCE(SUM(CASE WHEN pre_init_review_status = 'pending' THEN LEAST(pre_init_candidate_credit_seconds, human_edit_seconds) ELSE 0 END), 0)::BIGINT AS pending_review_seconds,
                COUNT(DISTINCT s.session_id)::BIGINT AS session_count,
                COALESCE(SUM(attempts), 0)::BIGINT AS prompt_count,
                ROUND((SUM(pesdo_score_permille::numeric * GREATEST(attempts, 1)) FILTER (WHERE (pesdo_score_permille <> 0 OR attempts > 0 OR human_edit_seconds > 0)) / NULLIF(SUM(GREATEST(attempts, 1)) FILTER (WHERE pesdo_score_permille IS NOT NULL AND (pesdo_score_permille <> 0 OR attempts > 0 OR human_edit_seconds > 0)), 0)))::BIGINT AS hacker_score_permille
         FROM productive_episodes e JOIN productive_episode_sessions s ON s.episode_id = e.id AND s.user_id = $1
         WHERE e.user_id = $1
           AND ($2::double precision IS NULL OR started_at >= to_timestamp($2::double precision / 1000.0))
           AND ($3::double precision IS NULL OR started_at < to_timestamp($3::double precision / 1000.0))",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let human_seconds = totals
        .try_get("human_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let agent_seconds = totals
        .try_get("agent_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let credited_seconds = totals
        .try_get("credited_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let pending_review_seconds = totals
        .try_get("pending_review_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let session_count = totals
        .try_get("session_count")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let hacker_score_permille = totals
        .try_get("hacker_score_permille")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let prompt_count = totals
        .try_get("prompt_count")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let day_rows = sqlx::query(
        "SELECT day, human_seconds, agent_seconds, credited_seconds, pending_review_seconds FROM (
           SELECT to_char(((started_at - make_interval(mins => $4)) AT TIME ZONE 'UTC')::date, 'YYYY-MM-DD') AS day,
                  SUM(human_edit_seconds)::BIGINT AS human_seconds,
                  SUM(agent_edit_seconds)::BIGINT AS agent_seconds,
                  SUM(LEAST(credited_seconds, human_edit_seconds))::BIGINT AS credited_seconds,
                  SUM(CASE WHEN pre_init_review_status = 'pending' THEN LEAST(pre_init_candidate_credit_seconds, human_edit_seconds) ELSE 0 END)::BIGINT AS pending_review_seconds
           FROM productive_episodes
           WHERE user_id = $1
             AND ($2::double precision IS NULL OR started_at >= to_timestamp($2::double precision / 1000.0))
             AND ($3::double precision IS NULL OR started_at < to_timestamp($3::double precision / 1000.0))
           GROUP BY ((started_at - make_interval(mins => $4)) AT TIME ZONE 'UTC')::date
           ORDER BY ((started_at - make_interval(mins => $4)) AT TIME ZONE 'UTC')::date DESC LIMIT $5
         ) recent_days ORDER BY day ASC",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .bind(timezone_offset_minutes)
    .bind(if from_ms.is_none() { 30_i64 } else { 366_i64 })
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut days = Vec::with_capacity(day_rows.len());
    for row in day_rows {
        days.push(UsageDay {
            day: row
                .try_get("day")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_seconds: row
                .try_get("agent_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            credited_seconds: row
                .try_get("credited_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pending_review_seconds: row
                .try_get("pending_review_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }

    let mut hours = Vec::new();
    if let (Some(from), Some(to)) = (from_ms, to_ms)
        && to.saturating_sub(from) <= 25 * 60 * 60 * 1000
    {
        let hour_rows = sqlx::query(
            "SELECT hour, COUNT(DISTINCT active_minute)::BIGINT AS active_minutes FROM (
               SELECT EXTRACT(HOUR FROM ((to_timestamp(time) AT TIME ZONE 'UTC') - make_interval(mins => $4)))::INTEGER AS hour,
                      date_trunc('minute', (to_timestamp(time) AT TIME ZONE 'UTC') - make_interval(mins => $4)) AS active_minute
               FROM heartbeats
               WHERE user_id = $1
                 AND time >= $2::double precision / 1000.0
                 AND time < $3::double precision / 1000.0
             ) activity GROUP BY hour ORDER BY hour ASC",
        )
        .bind(user_id)
        .bind(from)
        .bind(to)
        .bind(timezone_offset_minutes)
        .fetch_all(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut minutes_by_hour = [0_i64; 24];
        for row in hour_rows {
            let hour: i32 = row
                .try_get("hour")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if let Some(slot) = usize::try_from(hour)
                .ok()
                .and_then(|hour| minutes_by_hour.get_mut(hour))
            {
                *slot = row
                    .try_get("active_minutes")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            }
        }
        hours = minutes_by_hour
            .into_iter()
            .enumerate()
            .map(|(hour, active_minutes)| UsageHour {
                hour: format!("{hour:02}:00"),
                active_minutes,
            })
            .collect();
    }

    // Session-level points make the activity and score trend comparable. Keep
    // titles and project names, but never include prompt or transcript text.
    let session_rows = sqlx::query(
        "SELECT e.id::TEXT AS id,
                COALESCE(NULLIF(trim(p.name), ''), 'Unassigned project') AS project,
                COALESCE(NULLIF(e.session_titles[1], ''), 'Session ' || e.id::TEXT) AS title,
                COALESCE(NULLIF(trim(e.harness), ''), 'Other') AS harness,
                to_char(e.started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at,
                e.human_edit_seconds AS human_seconds,
                e.agent_edit_seconds AS agent_seconds,
                LEAST(e.credited_seconds, e.human_edit_seconds) AS credited_seconds,
                CASE WHEN e.pre_init_review_status = 'pending' THEN LEAST(e.pre_init_candidate_credit_seconds, e.human_edit_seconds) ELSE 0 END AS pending_review_seconds,
                e.pre_init_review_status,
                e.pesdo_score_permille AS hacker_score_permille
         FROM productive_episodes e LEFT JOIN projects p ON p.id = e.project_id
         WHERE e.user_id = $1
           AND ($2::double precision IS NULL OR e.started_at >= to_timestamp($2::double precision / 1000.0))
           AND ($3::double precision IS NULL OR e.started_at < to_timestamp($3::double precision / 1000.0))
         ORDER BY e.started_at DESC, e.id DESC LIMIT 1000",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut sessions = Vec::with_capacity(session_rows.len());
    for row in session_rows {
        sessions.push(UsageSession {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            project: row
                .try_get("project")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            title: row
                .try_get("title")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            harness: harness_label(
                row.try_get("harness")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            )
            .to_owned(),
            started_at: row
                .try_get("started_at")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_seconds: row
                .try_get("agent_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            credited_seconds: row
                .try_get("credited_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pending_review_seconds: row
                .try_get("pending_review_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pre_init_review_status: row
                .try_get("pre_init_review_status")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            hacker_score_permille: row
                .try_get("hacker_score_permille")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    sessions.reverse();

    let harness_rows = sqlx::query(
        "SELECT COALESCE(NULLIF(trim(harness), ''), 'Other') AS harness,
                SUM(LEAST(credited_seconds, human_edit_seconds))::BIGINT AS credited_seconds, COUNT(DISTINCT s.session_id)::BIGINT AS session_count
         FROM productive_episodes e JOIN productive_episode_sessions s ON s.episode_id = e.id AND s.user_id = $1
         WHERE e.user_id = $1
           AND ($2::double precision IS NULL OR started_at >= to_timestamp($2::double precision / 1000.0))
           AND ($3::double precision IS NULL OR started_at < to_timestamp($3::double precision / 1000.0))
         GROUP BY COALESCE(NULLIF(trim(harness), ''), 'Other')
         ORDER BY credited_seconds DESC, harness ASC",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut harness_totals = HashMap::new();
    for row in harness_rows {
        let harness = harness_label(
            row.try_get("harness")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        );
        let total = harness_totals
            .entry(harness.to_owned())
            .or_insert_with(|| HarnessUsage {
                harness: harness.to_owned(),
                credited_seconds: 0,
                session_count: 0,
            });
        total.credited_seconds += row
            .try_get::<i64, _>("credited_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        total.session_count += row
            .try_get::<i64, _>("session_count")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let mut harnesses: Vec<_> = harness_totals.into_values().collect();
    harnesses.sort_by(|left, right| {
        right
            .credited_seconds
            .cmp(&left.credited_seconds)
            .then_with(|| left.harness.cmp(&right.harness))
    });

    let language_rows = sqlx::query(
        "SELECT project_id, language, COUNT(*)::BIGINT AS samples FROM heartbeats
         WHERE user_id = $1 AND project_id IS NOT NULL AND NULLIF(trim(language), '') IS NOT NULL
           AND ($2::double precision IS NULL OR time >= $2::double precision / 1000.0)
           AND ($3::double precision IS NULL OR time < $3::double precision / 1000.0)
         GROUP BY project_id, language ORDER BY project_id ASC, samples DESC, language ASC",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut languages_by_project: HashMap<i64, Vec<String>> = HashMap::new();
    let mut language_totals: HashMap<String, i64> = HashMap::new();
    for row in language_rows {
        let project_id: i64 = row
            .try_get("project_id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let language: String = row
            .try_get("language")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let samples: i64 = row
            .try_get("samples")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        languages_by_project
            .entry(project_id)
            .or_default()
            .push(language.clone());
        *language_totals.entry(language).or_default() += samples;
    }
    let mut ranked_languages = language_totals.into_iter().collect::<Vec<_>>();
    ranked_languages.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let main_language = ranked_languages
        .first()
        .map(|(language, _)| language.clone());
    let auxiliary_languages = ranked_languages
        .iter()
        .skip(1)
        .take(3)
        .map(|(language, _)| language.clone())
        .collect();

    let project_rows = sqlx::query(
        "SELECT p.id, p.name, COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds,
                ROUND((SUM(e.pesdo_score_permille::numeric * GREATEST(e.attempts, 1)) FILTER (WHERE (e.pesdo_score_permille <> 0 OR e.attempts > 0 OR e.human_edit_seconds > 0)) / NULLIF(SUM(GREATEST(e.attempts, 1)) FILTER (WHERE e.pesdo_score_permille IS NOT NULL AND (e.pesdo_score_permille <> 0 OR e.attempts > 0 OR e.human_edit_seconds > 0)), 0)))::BIGINT AS hacker_score_permille,
                COUNT(DISTINCT s.session_id)::BIGINT AS episode_count
         FROM projects p LEFT JOIN productive_episodes e
           ON e.project_id = p.id AND e.user_id = $1
          AND ($2::double precision IS NULL OR e.started_at >= to_timestamp($2::double precision / 1000.0))
          AND ($3::double precision IS NULL OR e.started_at < to_timestamp($3::double precision / 1000.0))
         LEFT JOIN productive_episode_sessions s ON s.episode_id = e.id AND s.user_id = $1
         WHERE p.owner_id = $1 AND p.deleted_at IS NULL
         GROUP BY p.id, p.name
         HAVING COUNT(e.id) > 0 OR EXISTS (
           SELECT 1 FROM heartbeats h WHERE h.user_id = $1 AND h.project_id = p.id
             AND ($2::double precision IS NULL OR h.time >= $2::double precision / 1000.0)
             AND ($3::double precision IS NULL OR h.time < $3::double precision / 1000.0)
         )
         ORDER BY credited_seconds DESC, p.name ASC LIMIT 100",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut projects = Vec::with_capacity(project_rows.len());
    for row in project_rows {
        let id: i64 = row
            .try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let project_languages = languages_by_project.remove(&id).unwrap_or_default();
        projects.push(ProjectUsage {
            id,
            name: row
                .try_get("name")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            credited_seconds: row
                .try_get("credited_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            session_count: row
                .try_get("episode_count")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            hacker_score_permille: row
                .try_get("hacker_score_permille")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            main_language: project_languages.first().cloned(),
            auxiliary_languages: project_languages.into_iter().skip(1).take(3).collect(),
        });
    }

    let comparison_rows = sqlx::query(
        "SELECT MAX(e.id)::TEXT AS id,
                COALESCE((array_agg(NULLIF(e.session_titles[1], '') ORDER BY e.started_at DESC) FILTER (WHERE NULLIF(e.session_titles[1], '') IS NOT NULL))[1], MAX(p.name), 'Session ' || MAX(e.id)::TEXT) AS title,
                COALESCE(NULLIF(trim(MAX(e.harness)), ''), 'Unknown harness') AS harness,
                to_char(MIN(e.started_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at,
                SUM(e.human_edit_seconds)::BIGINT AS human_seconds,
                SUM(LEAST(e.credited_seconds, e.human_edit_seconds))::BIGINT AS credited_seconds,
                SUM(e.attempts)::INTEGER AS attempts,
                (array_agg(e.resolved ORDER BY e.started_at DESC, e.id DESC))[1] AS resolved,
                ROUND(SUM(e.pesdo_score_permille::numeric * GREATEST(e.attempts, 1)) / NULLIF(SUM(GREATEST(e.attempts, 1)) FILTER (WHERE e.pesdo_score_permille IS NOT NULL), 0))::INTEGER AS hacker_score_permille
         FROM productive_episodes e JOIN productive_episode_sessions s ON s.episode_id = e.id AND s.user_id = $1
         LEFT JOIN projects p ON p.id = e.project_id
         WHERE e.user_id = $1
           AND ($2::double precision IS NULL OR e.started_at >= to_timestamp($2::double precision / 1000.0))
           AND ($3::double precision IS NULL OR e.started_at < to_timestamp($3::double precision / 1000.0))
         GROUP BY s.session_id
         ORDER BY MAX(e.started_at) DESC, MAX(e.id) DESC LIMIT 2",
    )
    .bind(user_id)
    .bind(from_ms)
    .bind(to_ms)
    .fetch_all(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut comparison = Vec::with_capacity(comparison_rows.len());
    for row in comparison_rows {
        comparison.push(ComparisonSession {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            title: row
                .try_get("title")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            harness: harness_label(
                row.try_get("harness")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            )
            .to_owned(),
            started_at: row
                .try_get("started_at")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            credited_seconds: row
                .try_get("credited_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            attempts: row
                .try_get("attempts")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            resolved: row
                .try_get("resolved")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            hacker_score_permille: row
                .try_get("hacker_score_permille")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    let latest = comparison.first().cloned();
    let previous = comparison.get(1).cloned();

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(DashboardUsage {
        human_seconds,
        agent_seconds,
        credited_seconds,
        pending_review_seconds,
        session_count,
        prompt_count,
        hacker_score_permille,
        main_language,
        auxiliary_languages,
        days,
        hours,
        sessions,
        harnesses,
        projects,
        comparison: SessionComparison { latest, previous },
    }))
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route(
            "/api/v1/dashboard/stats",
            axum::routing::get(dashboard_stats),
        )
        .route(
            "/api/v1/dashboard/insights",
            axum::routing::get(dashboard_insights),
        )
        .route(
            "/api/v1/dashboard/snapshot",
            axum::routing::get(dashboard_snapshot),
        )
        .route(
            "/api/v1/dashboard/usage",
            axum::routing::get(dashboard_usage),
        )
}

pub(crate) async fn load_user_feedback(
    state: &AppState,
    user_id: i64,
) -> Result<Vec<UserFeedback>, StatusCode> {
    let feedback_rows = sqlx::query(
        "SELECT to_char(recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS recorded_at, f.feedback, f.annotation_label, f.project_id::TEXT AS project_id, p.name AS project_name,
                (SELECT CASE WHEN COUNT(DISTINCT e.id) = 1 THEN MIN(e.id)::TEXT END
                   FROM derived_session_transcript_turns t
                   JOIN productive_episodes e ON e.id = t.episode_id
                   WHERE e.user_id = f.user_id AND e.project_id = f.project_id
                     AND t.event_id = ANY(f.annotation_events)) AS episode_id
         FROM user_feedback f JOIN projects p ON p.id = f.project_id AND p.owner_id = f.user_id
         WHERE f.user_id = $1 AND p.deleted_at IS NULL ORDER BY f.recorded_at DESC, f.id DESC LIMIT 50",
    )
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(feedback_rows
        .into_iter()
        .filter_map(|row| {
            Some(UserFeedback {
                project_id: row.try_get("project_id").ok()?,
                project_name: row.try_get("project_name").ok()?,
                recorded_at: row.try_get("recorded_at").ok()?,
                feedback: row.try_get("feedback").ok()?,
                annotation_label: row.try_get("annotation_label").ok()?,
                episode_id: row.try_get("episode_id").ok()?,
            })
        })
        .collect())
}

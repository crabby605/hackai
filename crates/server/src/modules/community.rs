#![forbid(unsafe_code)]

//! Public-facing routes: health, leaderboard, and public user profiles.
//! These require no session cookie.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Json,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;
use std::sync::OnceLock;
use std::time::Instant;

use crate::AppState;

static START_TIME: OnceLock<Instant> = OnceLock::new();

fn started() -> Instant {
    *START_TIME.get_or_init(Instant::now)
}

#[derive(Serialize)]
pub struct HealthStatus {
    pub status: String,
    pub version: String,
    pub uptime_seconds: u64,
    pub components: serde_json::Value,
}

#[derive(Serialize)]
pub struct TrackerTrackerStats {
    pub trackertracker: u8,
    pub hours_total: f64,
    pub hours_week: f64,
    pub users: i64,
    pub updated_at: String,
}

fn credited_hours(seconds: i64) -> f64 {
    (seconds.max(0) as f64 / 360.0).round() / 10.0
}

pub async fn trackertracker_stats(
    State(state): State<AppState>,
) -> Result<(HeaderMap, Json<TrackerTrackerStats>), StatusCode> {
    let row = sqlx::query(
        "SELECT
            COALESCE(SUM(LEAST(a.credited_seconds, a.human_seconds)), 0)::BIGINT AS total_seconds,
            COALESCE(SUM(LEAST(a.credited_seconds, a.human_seconds))
                FILTER (WHERE a.day >= CURRENT_DATE - 6), 0)::BIGINT AS week_seconds,
            COUNT(DISTINCT a.user_id)
                FILTER (WHERE LEAST(a.credited_seconds, a.human_seconds) > 0)::BIGINT AS users,
            to_char(CURRENT_TIMESTAMP AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at
         FROM project_activity_days a
         LEFT JOIN projects p ON p.id = a.project_id
         WHERE a.project_id IS NULL OR p.deleted_at IS NULL",
    )
    .fetch_one(&state.db)
    .await
    .map_err(|error| {
        eprintln!("TrackerTracker stats query failed: {error}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let total_seconds = row
        .try_get::<i64, _>("total_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let week_seconds = row
        .try_get::<i64, _>("week_seconds")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let users = row
        .try_get::<i64, _>("users")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let updated_at = row
        .try_get::<String, _>("updated_at")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=600"),
    );
    Ok((
        headers,
        Json(TrackerTrackerStats {
            trackertracker: 1,
            hours_total: credited_hours(total_seconds),
            hours_week: credited_hours(week_seconds),
            users,
            updated_at,
        }),
    ))
}

pub async fn health(State(state): State<AppState>) -> Result<Json<HealthStatus>, StatusCode> {
    let db_ok = sqlx::query("SELECT 1").fetch_one(&state.db).await.is_ok();
    let components = serde_json::json!({
        "api": { "status": "operational" },
        "database": { "status": if db_ok { "operational" } else { "degraded" } },
    });
    Ok(Json(HealthStatus {
        status: if db_ok { "operational" } else { "degraded" }.into(),
        version: env!("CARGO_PKG_VERSION").into(),
        uptime_seconds: started().elapsed().as_secs(),
        components,
    }))
}

/// Public profile visible without auth. Only returned when profile_public = TRUE.
#[derive(Serialize)]
pub struct PublicProfile {
    pub username: String,
    pub is_admin: bool,
    pub display_name: Option<String>,
    pub avatar_url: Option<String>,
    pub country_code: Option<String>,
}

pub async fn public_profile(
    State(state): State<AppState>,
    Path(username): Path<String>,
) -> Result<Json<PublicProfile>, StatusCode> {
    let row = sqlx::query(
        "SELECT username, is_admin, display_name, avatar_url, country_code \
         FROM users WHERE username = $1 AND profile_public = TRUE AND shadow_banned = FALSE \
           AND NOT (banned AND (banned_until IS NULL OR banned_until > now()))",
    )
    .bind(username)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    Ok(Json(PublicProfile {
        username: row
            .try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        is_admin: row.try_get("is_admin").unwrap_or(false),
        display_name: row.try_get("display_name").ok(),
        avatar_url: row.try_get("avatar_url").ok(),
        country_code: row.try_get("country_code").ok(),
    }))
}

#[derive(Serialize)]
struct PublicStats {
    username: String,
    credited_seconds: i64,
    sessions: i64,
    primary_harness: Option<String>,
}

#[derive(Deserialize)]
struct PublicStatsQuery {
    project: Option<i64>,
}

async fn public_stats(
    State(state): State<AppState>,
    Path(username): Path<String>,
    Query(query): Query<PublicStatsQuery>,
) -> Result<Json<PublicStats>, StatusCode> {
    let row = sqlx::query(
        "SELECT u.username, COUNT(e.id)::BIGINT AS sessions,
                COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds
                , (SELECT lower(trim(he.harness)) FROM productive_episodes he
                   JOIN projects hp ON hp.id = he.project_id
                   WHERE he.user_id = u.id AND COALESCE(hp.stats_shared, u.profile_public)
                     AND hp.deleted_at IS NULL AND ($2::BIGINT IS NULL OR hp.id = $2)
                     AND NULLIF(trim(he.harness), '') IS NOT NULL
                   GROUP BY lower(trim(he.harness))
                   ORDER BY SUM(LEAST(he.credited_seconds, he.human_edit_seconds)) DESC, lower(trim(he.harness)) ASC LIMIT 1) AS primary_harness
         FROM users u
         LEFT JOIN projects p ON p.owner_id = u.id AND COALESCE(p.stats_shared, u.profile_public) AND p.deleted_at IS NULL
              AND ($2::BIGINT IS NULL OR p.id = $2)
         LEFT JOIN productive_episodes e ON e.project_id = p.id AND e.user_id = u.id
         WHERE u.username = $1 AND (u.profile_public OR p.id IS NOT NULL)
           AND NOT (u.banned AND (u.banned_until IS NULL OR u.banned_until > now())) AND u.shadow_banned = FALSE
           AND ($2::BIGINT IS NULL OR p.id IS NOT NULL)
         GROUP BY u.id",
    ).bind(username).bind(query.project).fetch_optional(&state.db).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(PublicStats {
        username: row
            .try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        credited_seconds: row
            .try_get("credited_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        sessions: row
            .try_get("sessions")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        primary_harness: row.try_get("primary_harness").ok(),
    }))
}

/// Leaderboard entry, public and opt-in only.
#[derive(Serialize)]
pub struct LeaderboardEntry {
    pub rank: i64,
    pub username: String,
    pub display_name: Option<String>,
    pub country_code: Option<String>,
    pub human_seconds: i64,
    pub projects: i64,
}

pub async fn leaderboard(
    State(state): State<AppState>,
) -> Result<Json<Vec<LeaderboardEntry>>, StatusCode> {
    // Rank opted-in public profiles by recorded human activity.
    // Projects and episodes are aggregated in separate CTEs to avoid the
    // project x episode fanout that multiplying joined rows would cause.
    let rows = sqlx::query(
        "WITH ep AS (
             SELECT user_id,
                    COALESCE(SUM(CASE WHEN pre_init_review_status IN ('not_applicable', 'approved') THEN human_edit_seconds ELSE 0 END), 0)::BIGINT AS human_seconds
             FROM productive_episodes GROUP BY user_id
         ),
         pc AS (
             SELECT owner_id, COUNT(*)::BIGINT AS projects
             FROM projects WHERE deleted_at IS NULL GROUP BY owner_id
         )
         SELECT ROW_NUMBER() OVER (ORDER BY COALESCE(ep.human_seconds, 0) DESC, u.username ASC) AS rank,
                u.username, u.display_name, u.country_code,
                COALESCE(ep.human_seconds, 0) AS human_seconds,
                COALESCE(pc.projects, 0) AS projects
         FROM users u
         LEFT JOIN ep ON ep.user_id = u.id
         LEFT JOIN pc ON pc.owner_id = u.id
         WHERE u.profile_public = TRUE
           AND u.leaderboard_opt_out = FALSE
           AND u.shadow_banned = FALSE
           AND NOT (u.banned AND (u.banned_until IS NULL OR u.banned_until > now()))
         ORDER BY human_seconds DESC, u.username ASC
         LIMIT 100",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(LeaderboardEntry {
            rank: row
                .try_get::<i64, _>("rank")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            username: row
                .try_get("username")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            display_name: row.try_get("display_name").ok(),
            country_code: row.try_get("country_code").ok(),
            human_seconds: row
                .try_get::<i64, _>("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            projects: row
                .try_get::<i64, _>("projects")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct StatsCardReferral {
    source: String,
}

async fn record_stats_card_referral(
    State(state): State<AppState>,
    Json(body): Json<StatsCardReferral>,
) -> Result<StatusCode, StatusCode> {
    if body.source.is_empty() || body.source.len() > 64 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let source = match body.source.to_ascii_lowercase().as_str() {
        "github" => "github",
        "linkedin" => "linkedin",
        "discord" => "discord",
        "slack" => "slack",
        "website" => "website",
        _ => "other",
    };
    sqlx::query(
        "INSERT INTO stats_card_referrals (day, source)
         VALUES ((now() AT TIME ZONE 'UTC')::date, $1)
         ON CONFLICT (day, source) DO UPDATE SET visits = stats_card_referrals.visits + 1",
    )
    .bind(source)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route(
            "/api/v1/stats-card-referrals",
            post(record_stats_card_referral),
        )
        .route("/api/v1/health", get(health))
        .route("/api/v1/public/trackertracker", get(trackertracker_stats))
        .route("/api/v1/leaderboard", get(leaderboard))
        .route("/api/v1/users/{username}", get(public_profile))
        .route("/api/v1/users/{username}/stats", get(public_stats))
}

#[cfg(test)]
mod trackertracker_tests {
    use super::credited_hours;

    #[test]
    fn trackertracker_hours_are_non_negative_and_rounded_to_tenths() {
        assert_eq!(credited_hours(-3600), 0.0);
        assert_eq!(credited_hours(0), 0.0);
        assert_eq!(credited_hours(1800), 0.5);
        assert_eq!(credited_hours(3599), 1.0);
        assert_eq!(credited_hours(5400), 1.5);
    }
}

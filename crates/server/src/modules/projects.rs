#![forbid(unsafe_code)]

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::{AppState, get_user_id};

#[derive(Debug, Deserialize)]
pub struct ProjectsQuery {
    #[serde(default)]
    pub sort: String,
}

#[derive(Serialize)]
pub struct ProjectSummary {
    pub id: i64,
    pub name: String,
    pub total_seconds: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub last_active: Option<String>,
    pub avg_pesdo_score_permille: Option<i32>,
}

#[derive(Serialize)]
pub struct ProjectDetail {
    pub private: bool,
    pub stats_shared: Option<bool>,
    pub ysws_program: Option<String>,
    pub ysws_program_id: Option<i64>,
    pub ysws_review_opt_in: bool,
    pub id: String,
    pub name: String,
    pub total_seconds: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub last_active: Option<String>,
    pub episodes: i64,
    pub rollups: Vec<RollupDay>,
    pub harnesses: Vec<String>,
    pub git_url: Option<String>,
}

async fn project_harnesses(db: &sqlx::PgPool, project_id: i64) -> Result<Vec<String>, StatusCode> {
    sqlx::query_scalar(
        "SELECT DISTINCT replace(lower(trim(harness)), ' ', '-') FROM (
            SELECT harness FROM productive_episodes WHERE project_id = $1
            UNION SELECT harness FROM harness_events WHERE project_id = $1
            UNION SELECT harness FROM prompt_events WHERE project_id = $1
        ) sources WHERE NULLIF(trim(harness), '') IS NOT NULL ORDER BY 1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Serialize)]
pub struct RollupDay {
    pub day: String,
    pub total_seconds: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
}

#[derive(Serialize)]
pub struct EpisodeSummary {
    pub id: String,
    pub started_at: String,
    pub ended_at: String,
    pub duration: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub credit_source: String,
    pub pre_init_review_status: String,
    pub pending_review_seconds: i64,
    pub resolved: bool,
    pub attempts: i32,
    pub pesdo_score_permille: Option<i32>,
}

#[derive(Deserialize)]
pub struct UpdateProjectRequest {
    pub private: Option<bool>,
    pub stats_sharing: Option<String>,
    pub name: Option<String>,
    pub git_url: Option<String>,
    pub ysws_review_opt_in: Option<bool>,
    #[serde(default, deserialize_with = "deserialize_nullable_i64")]
    pub ysws_program_id: Option<Option<i64>>,
}

fn deserialize_nullable_i64<'de, D>(deserializer: D) -> Result<Option<Option<i64>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Option::<i64>::deserialize(deserializer).map(Some)
}

pub async fn projects_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<ProjectsQuery>,
) -> Result<Json<Vec<ProjectSummary>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub).await.map_err(|error| {
        eprintln!("projects user lookup failed: {error}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let rows = match query.sort.as_str() {
        "last_worked_desc" => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY last_active DESC NULLS LAST",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
        "last_worked_asc" => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY last_active ASC NULLS FIRST",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
        "name_asc" => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY p.name ASC",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
        "name_desc" => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY p.name DESC",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
        "time_asc" => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY total_seconds ASC",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
        _ => {
            sqlx::query(
                "SELECT p.id, p.name, \
             COALESCE(SUM(LEAST(r.credited_seconds, r.human_seconds)), 0)::BIGINT AS total_seconds, \
             COALESCE(SUM(r.human_seconds), 0)::BIGINT AS human_seconds, \
             COALESCE(SUM(r.agent_seconds), 0)::BIGINT AS agent_seconds, \
             to_char(MAX(r.day), 'YYYY-MM-DD') AS last_active, \
             (SELECT ROUND(AVG(e.pesdo_score_permille))::INTEGER FROM productive_episodes e WHERE e.project_id = p.id AND e.user_id = $1) AS avg_pesdo_score_permille \
          FROM projects p \
          LEFT JOIN project_activity_days r ON r.project_id = p.id AND r.user_id = $1 \
          WHERE p.owner_id = $1 AND p.deleted_at IS NULL \
          GROUP BY p.id, p.name \
          ORDER BY total_seconds DESC",
            )
            .bind(user_id)
            .fetch_all(&state.db)
            .await
        }
    }
    .map_err(|error| {
        eprintln!("projects query failed: {error}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(ProjectSummary {
            id: row
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            name: row
                .try_get("name")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            total_seconds: row
                .try_get("total_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get("human_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_seconds: row
                .try_get("agent_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            last_active: row
                .try_get("last_active")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            avg_pesdo_score_permille: row
                .try_get("avg_pesdo_score_permille")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(Json(out))
}

pub async fn project_detail(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<ProjectDetail>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let is_admin: bool =
        sqlx::query_scalar("SELECT is_admin OR is_ultra_admin FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let project_owner_id: i64 =
        sqlx::query_scalar("SELECT owner_id FROM projects WHERE id = $1 AND deleted_at IS NULL")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
    if project_owner_id != user_id && !is_admin {
        return Err(StatusCode::NOT_FOUND);
    }

    let project = sqlx::query(
        "SELECT p.id, p.name, p.private, p.stats_shared, p.ysws_review_opt_in, p.ysws_program_id, \
                 (SELECT name FROM ysws_programs WHERE id = p.ysws_program_id) AS ysws_program, \
                 COALESCE(r.total_seconds, 0)::BIGINT AS total_seconds, \
                 COALESCE(r.human_seconds, 0)::BIGINT AS human_seconds, \
                 COALESCE(r.agent_seconds, 0)::BIGINT AS agent_seconds, \
                 r.last_active, repo.remote_url AS git_url, \
                 COALESCE(e.episodes, 0)::BIGINT AS episodes \
          FROM projects p \
          LEFT JOIN ( \
              SELECT project_id, \
                  SUM(LEAST(credited_seconds, human_seconds)) AS total_seconds, \
                  SUM(human_seconds) AS human_seconds, \
                  SUM(agent_seconds) AS agent_seconds, \
                  to_char(MAX(day), 'YYYY-MM-DD') AS last_active \
              FROM project_activity_days WHERE user_id = $1 GROUP BY project_id \
          ) r ON r.project_id = p.id \
          LEFT JOIN repositories repo ON repo.project_id = p.id \
          LEFT JOIN ( \
              SELECT pe.project_id, COUNT(DISTINCT s.session_id) AS episodes \
              FROM productive_episodes pe JOIN productive_episode_sessions s ON s.episode_id = pe.id AND s.user_id = $1 \
              WHERE pe.user_id = $1 GROUP BY pe.project_id \
          ) e ON e.project_id = p.id \
          WHERE p.id = $2 AND p.owner_id = $1 AND p.deleted_at IS NULL",
    )
    .bind(project_owner_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    let rollups = sqlx::query(
        "SELECT to_char(day, 'YYYY-MM-DD') AS day, \
                 COALESCE(credited_seconds, 0)::BIGINT AS total_seconds, \
                 COALESCE(human_seconds, 0)::BIGINT AS human_seconds, \
                 COALESCE(agent_seconds, 0)::BIGINT AS agent_seconds \
          FROM project_activity_days \
          WHERE project_id = $1 AND user_id = $2 \
          ORDER BY day DESC \
          LIMIT 60",
    )
    .bind(id)
    .bind(project_owner_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let rollup_days: Vec<RollupDay> = rollups
        .into_iter()
        .map(|row| RollupDay {
            day: row.try_get("day").unwrap_or_default(),
            total_seconds: row.try_get("total_seconds").unwrap_or(0),
            human_seconds: row.try_get("human_seconds").unwrap_or(0),
            agent_seconds: row.try_get("agent_seconds").unwrap_or(0),
        })
        .collect();

    Ok(Json(ProjectDetail {
        stats_shared: project
            .try_get("stats_shared")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ysws_program: project.try_get("ysws_program").ok().flatten(),
        ysws_program_id: project.try_get("ysws_program_id").ok().flatten(),
        ysws_review_opt_in: project.try_get("ysws_review_opt_in").unwrap_or(false),
        private: project
            .try_get("private")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        id: project
            .try_get::<i64, _>("id")
            .unwrap_or_default()
            .to_string(),
        name: project.try_get("name").unwrap_or_default(),
        total_seconds: project.try_get("total_seconds").unwrap_or(0),
        human_seconds: project.try_get("human_seconds").unwrap_or(0),
        agent_seconds: project.try_get("agent_seconds").unwrap_or(0),
        last_active: project.try_get("last_active").ok().flatten(),
        episodes: project.try_get("episodes").unwrap_or(0),
        rollups: rollup_days,
        harnesses: project_harnesses(
            &state.db,
            project
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        )
        .await?,
        git_url: project.try_get("git_url").ok().flatten(),
    }))
}

pub async fn project_detail_by_name(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<ProjectDetail>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let project = sqlx::query(
        "SELECT p.id, p.name, p.private, p.stats_shared, p.ysws_review_opt_in, p.ysws_program_id, \
                 (SELECT name FROM ysws_programs WHERE id = p.ysws_program_id) AS ysws_program, \
                 COALESCE(r.total_seconds, 0)::BIGINT AS total_seconds, \
                 COALESCE(r.human_seconds, 0)::BIGINT AS human_seconds, \
                 COALESCE(r.agent_seconds, 0)::BIGINT AS agent_seconds, \
                 r.last_active, repo.remote_url AS git_url, \
                 COALESCE(e.episodes, 0)::BIGINT AS episodes \
          FROM projects p \
          LEFT JOIN ( \
              SELECT project_id, \
                  SUM(LEAST(credited_seconds, human_seconds)) AS total_seconds, \
                  SUM(human_seconds) AS human_seconds, \
                  SUM(agent_seconds) AS agent_seconds, \
                  to_char(MAX(day), 'YYYY-MM-DD') AS last_active \
              FROM project_activity_days WHERE user_id = $1 GROUP BY project_id \
          ) r ON r.project_id = p.id \
          LEFT JOIN repositories repo ON repo.project_id = p.id \
          LEFT JOIN ( \
              SELECT pe.project_id, COUNT(DISTINCT s.session_id) AS episodes \
              FROM productive_episodes pe JOIN productive_episode_sessions s ON s.episode_id = pe.id AND s.user_id = $1 \
              WHERE pe.user_id = $1 GROUP BY pe.project_id \
          ) e ON e.project_id = p.id \
          WHERE p.name = $2 AND p.owner_id = $1 AND p.deleted_at IS NULL",
    )
    .bind(user_id)
    .bind(&name)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    let id: i64 = project.try_get("id").unwrap_or_default();
    let rollups = sqlx::query(
        "SELECT to_char(day, 'YYYY-MM-DD') AS day, \
                 COALESCE(credited_seconds, 0)::BIGINT AS total_seconds, \
                 COALESCE(human_seconds, 0)::BIGINT AS human_seconds, \
                 COALESCE(agent_seconds, 0)::BIGINT AS agent_seconds \
          FROM project_activity_days \
          WHERE project_id = $1 AND user_id = $2 \
          ORDER BY day DESC \
          LIMIT 60",
    )
    .bind(id)
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let rollup_days: Vec<RollupDay> = rollups
        .into_iter()
        .map(|row| RollupDay {
            day: row.try_get("day").unwrap_or_default(),
            total_seconds: row.try_get("total_seconds").unwrap_or(0),
            human_seconds: row.try_get("human_seconds").unwrap_or(0),
            agent_seconds: row.try_get("agent_seconds").unwrap_or(0),
        })
        .collect();

    Ok(Json(ProjectDetail {
        stats_shared: project
            .try_get("stats_shared")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ysws_program: project.try_get("ysws_program").ok().flatten(),
        ysws_program_id: project.try_get("ysws_program_id").ok().flatten(),
        ysws_review_opt_in: project.try_get("ysws_review_opt_in").unwrap_or(false),
        private: project
            .try_get("private")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        id: project
            .try_get::<i64, _>("id")
            .unwrap_or_default()
            .to_string(),
        name: project.try_get("name").unwrap_or_default(),
        total_seconds: project.try_get("total_seconds").unwrap_or(0),
        human_seconds: project.try_get("human_seconds").unwrap_or(0),
        agent_seconds: project.try_get("agent_seconds").unwrap_or(0),
        last_active: project.try_get("last_active").ok().flatten(),
        episodes: project.try_get("episodes").unwrap_or(0),
        rollups: rollup_days,
        harnesses: project_harnesses(
            &state.db,
            project
                .try_get("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        )
        .await?,
        git_url: project.try_get("git_url").ok().flatten(),
    }))
}

pub async fn project_episodes(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Vec<EpisodeSummary>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let is_admin: bool =
        sqlx::query_scalar("SELECT is_admin OR is_ultra_admin FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let owner_id: i64 =
        sqlx::query_scalar("SELECT owner_id FROM projects WHERE id = $1 AND deleted_at IS NULL")
            .bind(id)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
    if owner_id != user_id && !is_admin {
        return Err(StatusCode::NOT_FOUND);
    }

    let rows = sqlx::query(
        "SELECT id, \
                 to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at, \
                 to_char(ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS ended_at, \
                 EXTRACT(EPOCH FROM (ended_at - started_at))::BIGINT AS duration, \
                human_edit_seconds, agent_edit_seconds, credited_seconds, resolved, attempts, pesdo_score_permille, pre_init_review_status, pre_init_candidate_credit_seconds, credit_source \
          FROM productive_episodes \
          WHERE project_id = $1 AND user_id = $2 \
          ORDER BY started_at DESC \
          LIMIT 100",
    )
    .bind(id)
    .bind(owner_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let episodes: Vec<EpisodeSummary> = rows
        .into_iter()
        .map(|row| EpisodeSummary {
            id: row.try_get::<i64, _>("id").unwrap_or_default().to_string(),
            started_at: row.try_get("started_at").unwrap_or_default(),
            ended_at: row.try_get("ended_at").unwrap_or_default(),
            duration: row.try_get("duration").unwrap_or(0),
            human_seconds: row.try_get("human_edit_seconds").unwrap_or(0),
            agent_seconds: row.try_get("agent_edit_seconds").unwrap_or(0),
            credited_seconds: row.try_get("credited_seconds").unwrap_or(0),
            credit_source: row.try_get("credit_source").unwrap_or_default(),
            pre_init_review_status: row
                .try_get("pre_init_review_status")
                .unwrap_or_else(|_| "not_applicable".to_owned()),
            pending_review_seconds: row
                .try_get("pre_init_candidate_credit_seconds")
                .unwrap_or(0),
            resolved: row.try_get("resolved").unwrap_or(false),
            attempts: row.try_get("attempts").unwrap_or(1),
            pesdo_score_permille: row.try_get("pesdo_score_permille").ok(),
        })
        .collect();

    Ok(Json(episodes))
}

pub async fn project_episodes_by_name(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Json<Vec<EpisodeSummary>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let project_id = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM projects WHERE name = $1 AND owner_id = $2 AND deleted_at IS NULL",
    )
    .bind(&name)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    let rows = sqlx::query(
        "SELECT id, \
                 to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at, \
                 to_char(ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS ended_at, \
                 EXTRACT(EPOCH FROM (ended_at - started_at))::BIGINT AS duration, \
                human_edit_seconds, agent_edit_seconds, credited_seconds, resolved, attempts, pesdo_score_permille, pre_init_review_status, pre_init_candidate_credit_seconds, credit_source \
          FROM productive_episodes \
          WHERE project_id = $1 AND user_id = $2 \
          ORDER BY started_at DESC \
          LIMIT 100",
    )
    .bind(project_id)
    .bind(user_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let episodes: Vec<EpisodeSummary> = rows
        .into_iter()
        .map(|row| EpisodeSummary {
            id: row.try_get::<i64, _>("id").unwrap_or_default().to_string(),
            started_at: row.try_get("started_at").unwrap_or_default(),
            ended_at: row.try_get("ended_at").unwrap_or_default(),
            duration: row.try_get("duration").unwrap_or(0),
            human_seconds: row.try_get("human_edit_seconds").unwrap_or(0),
            agent_seconds: row.try_get("agent_edit_seconds").unwrap_or(0),
            credited_seconds: row.try_get("credited_seconds").unwrap_or(0),
            credit_source: row.try_get("credit_source").unwrap_or_default(),
            pre_init_review_status: row
                .try_get("pre_init_review_status")
                .unwrap_or_else(|_| "not_applicable".to_owned()),
            pending_review_seconds: row
                .try_get("pre_init_candidate_credit_seconds")
                .unwrap_or(0),
            resolved: row.try_get("resolved").unwrap_or(false),
            attempts: row.try_get("attempts").unwrap_or(1),
            pesdo_score_permille: row.try_get("pesdo_score_permille").ok(),
        })
        .collect();

    Ok(Json(episodes))
}

pub async fn delete_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let deleted = sqlx::query(
        "UPDATE projects SET deleted_at = now() WHERE id = $1 AND owner_id = $2 AND deleted_at IS NULL RETURNING id",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    Ok(Json(
        serde_json::json!({ "status": "deleted", "id": deleted.try_get::<i64, _>("id").unwrap_or(id) }),
    ))
}

pub async fn update_project(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<UpdateProjectRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let name = body.name.map(|value| value.trim().to_owned());
    if name.as_ref().is_some_and(|value| {
        value.is_empty() || value.len() > 128 || value.chars().any(char::is_control)
    }) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let git_url = body.git_url.map(|value| value.trim().to_owned());
    if git_url.as_ref().is_some_and(|value| {
        value.len() > 2_048
            || url::Url::parse(value)
                .ok()
                .is_none_or(|parsed| !matches!(parsed.scheme(), "https" | "http"))
    }) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let stats_shared = match body.stats_sharing.as_deref() {
        None | Some("profile") => None,
        Some("include") => Some(true),
        Some("exclude") => Some(false),
        Some(_) => return Err(StatusCode::BAD_REQUEST),
    };
    if name.is_none()
        && git_url.is_none()
        && body.private.is_none()
        && body.stats_sharing.is_none()
        && body.ysws_review_opt_in.is_none()
        && body.ysws_program_id.is_none()
    {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut transaction = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Some(Some(program_id)) = body.ysws_program_id {
        let valid_program: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ysws_programs WHERE id = $1 AND source_id IS NOT NULL AND is_listed)")
                .bind(program_id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !valid_program {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let next_program = body.ysws_program_id.flatten();
    if body.ysws_review_opt_in == Some(true)
        || (body.ysws_program_id.is_some() && next_program.is_some())
    {
        let eligible: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM projects WHERE id = $1 AND owner_id = $2 AND ysws_program_id IS NOT NULL AND deleted_at IS NULL)")
            .bind(id).bind(user_id).fetch_one(&mut *transaction).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if body.ysws_review_opt_in == Some(true) && !eligible {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    if let Some(name) = name.as_deref() {
        // The CLI keeps syncing under the old name.
        sqlx::query(
            "INSERT INTO project_sync_names (owner_id, name, project_id) \
             SELECT owner_id, name, id FROM projects \
             WHERE id = $1 AND owner_id = $2 AND deleted_at IS NULL AND name <> $3 \
             ON CONFLICT (owner_id, name) DO NOTHING",
        )
        .bind(id)
        .bind(user_id)
        .bind(name)
        .execute(&mut *transaction)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    let updated = sqlx::query(
        "UPDATE projects SET name = COALESCE($1, name), private = COALESCE($4, private), stats_shared = CASE WHEN $5 THEN $6 ELSE stats_shared END, ysws_program_id = CASE WHEN $8 THEN $9 ELSE ysws_program_id END, ysws_review_opt_in = CASE WHEN $8 THEN FALSE ELSE COALESCE($7, ysws_review_opt_in) END WHERE id = $2 AND owner_id = $3 AND deleted_at IS NULL RETURNING name, private, ysws_review_opt_in, ysws_program_id",
    )
    .bind(name.as_deref())
    .bind(id)
    .bind(user_id)
    .bind(body.private)
    .bind(body.stats_sharing.is_some())
    .bind(stats_shared)
    .bind(body.ysws_review_opt_in)
    .bind(body.ysws_program_id.is_some())
    .bind(next_program)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    if body.ysws_program_id.is_some() {
        sqlx::query("DELETE FROM ysws_project_reviewers WHERE project_id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    if let Some(remote_url) = git_url.as_deref() {
        let result = sqlx::query("UPDATE repositories SET remote_url = $1 WHERE project_id = $2")
            .bind(remote_url)
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if result.rows_affected() == 0 {
            sqlx::query("INSERT INTO repositories (project_id, remote_url) VALUES ($1, $2)")
                .bind(id)
                .bind(remote_url)
                .execute(&mut *transaction)
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
    }
    transaction
        .commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({
        "status": "updated",
        "name": updated.try_get::<String, _>("name").unwrap_or_default(),
        "git_url": git_url,
        "private": updated.try_get::<bool, _>("private").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        "ysws_review_opt_in": updated.try_get::<bool, _>("ysws_review_opt_in").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        "ysws_program_id": updated.try_get::<Option<i64>, _>("ysws_program_id").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    })))
}

pub async fn merge_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let source = body
        .get("source_project_id")
        .and_then(|v| v.as_i64())
        .ok_or(StatusCode::BAD_REQUEST)?;
    let target = body
        .get("target_project_id")
        .and_then(|v| v.as_i64())
        .ok_or(StatusCode::BAD_REQUEST)?;

    if source == target {
        return Err(StatusCode::BAD_REQUEST);
    }

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    crate::hackatime::lock(&mut tx, user_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let owned: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM projects WHERE id IN ($1, $2) AND owner_id = $3 AND deleted_at IS NULL",
    )
    .bind(source)
    .bind(target)
    .bind(user_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if owned != 2 {
        return Err(StatusCode::NOT_FOUND);
    }

    // Later syncs from the source folder go to the target.
    sqlx::query("UPDATE project_sync_names SET project_id = $1 WHERE project_id = $2")
        .bind(target)
        .bind(source)
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query(
        "INSERT INTO project_sync_names (owner_id, name, project_id) \
         SELECT owner_id, name, $1 FROM projects WHERE id = $2 \
         ON CONFLICT (owner_id, name) DO NOTHING",
    )
    .bind(target)
    .bind(source)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // A block already in the target would violate its unique key when moved.
    sqlx::query(
        "DELETE FROM productive_episodes s USING productive_episodes t \
         WHERE s.project_id = $2 AND s.user_id = $3 AND t.project_id = $1 AND t.user_id = $3 \
           AND t.session_key = s.session_key AND t.started_at = s.started_at",
    )
    .bind(target)
    .bind(source)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let moved = sqlx::query(
        "UPDATE productive_episodes SET project_id = $1 WHERE project_id = $2 AND user_id = $3",
    )
    .bind(target)
    .bind(source)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // The next refresh asks Hackatime for the names of both projects.
    sqlx::query(
        "WITH moved AS (DELETE FROM hackatime_blocks WHERE project_id = $2 RETURNING *), \
         reset AS (UPDATE projects SET hackatime_checked_at = NULL WHERE id = $1) \
         INSERT INTO hackatime_blocks \
         SELECT user_id, $1, started_at, ended_at, spans, human_seconds FROM moved \
         ON CONFLICT (project_id, started_at) DO NOTHING",
    )
    .bind(target)
    .bind(source)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let changed = crate::credit::remove_overlap(&mut tx, user_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // Unsigned until the next sync, rather than looking tampered with.
    sqlx::query("UPDATE productive_episodes SET credit_proof_id = NULL WHERE id = ANY($1)")
        .bind(changed)
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    crate::hackatime::recalculate(&mut tx, user_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let _ = sqlx::query(
        "UPDATE projects SET deleted_at = now() WHERE id = $1 AND owner_id = $2 AND deleted_at IS NULL",
    )
    .bind(source)
    .bind(user_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "status": "merged",
        "moved_episodes": moved.rows_affected(),
    })))
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/v1/projects", axum::routing::get(projects_list))
        .route(
            "/api/v1/projects/{id}",
            axum::routing::delete(delete_project).patch(update_project),
        )
        .route(
            "/api/v1/projects/{id}/detail",
            axum::routing::get(project_detail),
        )
        .route(
            "/api/v1/projects/{id}/episodes",
            axum::routing::get(project_episodes),
        )
        .route(
            "/api/v1/projects/by-name/{name}/detail",
            axum::routing::get(project_detail_by_name),
        )
        .route(
            "/api/v1/projects/by-name/{name}/episodes",
            axum::routing::get(project_episodes_by_name),
        )
        .route(
            "/api/v1/projects/merge",
            axum::routing::post(merge_projects),
        )
}

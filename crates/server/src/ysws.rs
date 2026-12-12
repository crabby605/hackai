#![forbid(unsafe_code)]

//! Program-scoped YSWS summaries and review exports.
//! Reviewer permissions are project assignments, never account-wide roles.

use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
    routing::{get, put},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::AppState;

#[derive(Deserialize)]
struct NewProgram {
    slug: String,
    name: String,
}

#[derive(Deserialize)]
struct ProgramProject {
    program_id: Option<i64>,
}

#[derive(Deserialize)]
struct ReviewQuery {
    project_id: Option<i64>,
    after_id: Option<i64>,
    limit: Option<u32>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ProgramProjectRow {
    id: i64,
    name: String,
    owner_id: i64,
    username: String,
    episodes: i64,
    human_seconds: i64,
    agent_seconds: i64,
    credited_seconds: i64,
}

#[derive(Serialize, sqlx::FromRow)]
struct SessionRow {
    id: i64,
    project_id: i64,
    project_name: String,
    harness: Option<String>,
    started_at_ms: i64,
    ended_at_ms: i64,
    credited_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
    activity_seconds: Option<serde_json::Value>,
}

#[derive(Serialize, sqlx::FromRow)]
struct UserSummary {
    id: i64,
    username: String,
    profile_public: bool,
}

#[derive(Serialize)]
struct ReviewTotals {
    session_count: i64,
    credited_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
}

#[derive(Serialize)]
struct ReviewExport {
    schema_version: u8,
    user: UserSummary,
    program: ProgramSummary,
    totals: ReviewTotals,
    sessions: Vec<SessionRow>,
    next_after_id: Option<i64>,
}

#[derive(Serialize, sqlx::FromRow)]
struct ProgramSummary {
    id: i64,
    slug: String,
    name: String,
}

#[derive(Serialize)]
struct YswStats {
    username: String,
    user_id: String,
    status: &'static str,
    total_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
    credited_seconds: i64,
    projects: Vec<YswProjectStat>,
}

#[derive(Serialize)]
struct YswProjectStat {
    id: i64,
    name: String,
    total_seconds: i64,
    human_seconds: i64,
    agent_seconds: i64,
    credited_seconds: i64,
    session_count: i64,
}

pub fn routes() -> axum::Router<crate::AppState> {
    axum::Router::new()
        .route("/api/v1/ysws/programs", get(list_programs))
        .route("/api/v1/ysws/program-catalog", get(program_catalog))
        .route("/api/v1/ysws/programs/{slug}/projects", get(program_projects))
        .route("/api/v1/ysws/programs/{slug}/users/{user_id}/stats", get(program_stats))
        .route("/api/v1/ysws/programs/{slug}/users/{user_id}/review", get(program_review))
        .route("/api/v1/admin/ysws/programs", get(admin_programs).post(create_program))
        .route("/api/v1/admin/projects/{project_id}/ysws-program", put(set_project_program))
        .route(
            "/api/v1/admin/ysws/programs/{program_id}/projects/{project_id}/reviewers/{reviewer_id}",
            put(assign_reviewer).delete(remove_reviewer),
        )
        .route("/api/v1/admin/ysws/review-access-log", get(review_access_log))
}

async fn audit_admin_action(
    state: &AppState,
    actor_id: i64,
    target_user_id: Option<i64>,
    action: &str,
    details: serde_json::Value,
    headers: &HeaderMap,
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
    sqlx::query("INSERT INTO admin_audit_log (admin_user_id, target_user_id, action, details, ip_address, user_agent) VALUES ($1, $2, $3, $4, $5::INET, $6)")
        .bind(actor_id).bind(target_user_id).bind(action).bind(details).bind(ip).bind(user_agent)
        .execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(())
}

async fn actor(state: &AppState, headers: &HeaderMap) -> Result<(i64, bool), StatusCode> {
    let subject = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query("SELECT id, is_admin, is_ultra_admin FROM users WHERE auth_subject = $1")
        .bind(subject)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let admin = row.try_get::<bool, _>("is_admin").unwrap_or(false)
        || row.try_get::<bool, _>("is_ultra_admin").unwrap_or(false);
    Ok((
        row.try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        admin,
    ))
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<i64, StatusCode> {
    let (id, is_admin) = actor(state, headers).await?;
    if !is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(id)
}

async fn program_for_slug(state: &AppState, slug: &str) -> Result<ProgramSummary, StatusCode> {
    sqlx::query_as::<_, ProgramSummary>("SELECT id, slug, name FROM ysws_programs WHERE slug = $1")
        .bind(slug)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)
}

async fn resolve_subject(state: &AppState, value: &str) -> Result<(i64, String), StatusCode> {
    let parsed_id = value.parse::<i64>().ok().filter(|id| *id > 0);
    let row = sqlx::query(
        "SELECT id, username FROM users
         WHERE username = $1 OR slack_id = $1 OR ($2::BIGINT IS NOT NULL AND id = $2)
         ORDER BY (username = $1) DESC, (slack_id = $1) DESC LIMIT 1",
    )
    .bind(value)
    .bind(parsed_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    Ok((
        row.try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        row.try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    ))
}

async fn ensure_subject_access(
    state: &AppState,
    reviewer_id: i64,
    is_admin: bool,
    program_id: i64,
    subject_user_id: i64,
    project_id: Option<i64>,
) -> Result<(), StatusCode> {
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM projects p
            WHERE p.owner_id = $2 AND p.ysws_program_id = $4 AND p.deleted_at IS NULL
              AND p.ysws_review_opt_in = TRUE
              AND ($5::BIGINT IS NULL OR p.id = $5)
              AND ($3 OR EXISTS (
                  SELECT 1 FROM ysws_project_reviewers r
                  WHERE r.user_id = $1 AND r.project_id = p.id
              ))
        )",
    )
    .bind(reviewer_id)
    .bind(subject_user_id)
    .bind(is_admin)
    .bind(program_id)
    .bind(project_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !exists {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(())
}

async fn list_programs(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl IntoResponse, StatusCode> {
    let (reviewer_id, is_admin) = actor(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT DISTINCT p.id, p.slug, p.name
         FROM ysws_programs p
         LEFT JOIN projects pr ON pr.ysws_program_id = p.id
         LEFT JOIN ysws_project_reviewers r ON r.project_id = pr.id
         WHERE $1 OR (r.user_id = $2 AND pr.ysws_review_opt_in = TRUE)
         ORDER BY p.name, p.id",
    )
    .bind(is_admin)
    .bind(reviewer_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let values = rows
        .into_iter()
        .map(|row| {
            Ok(serde_json::json!({
                "id": row.try_get::<i64, _>("id").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                "slug": row.try_get::<String, _>("slug").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                "name": row.try_get::<String, _>("name").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            }))
        })
        .collect::<Result<Vec<_>, StatusCode>>()?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(values),
    ))
}

async fn program_catalog(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<ProgramSummary>>, StatusCode> {
    actor(&state, &headers).await?;
    let rows = sqlx::query_as::<_, ProgramSummary>(
        "SELECT id, slug, name FROM ysws_programs ORDER BY name, id",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(rows))
}

async fn program_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(slug): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let (reviewer_id, is_admin) = actor(&state, &headers).await?;
    let program = program_for_slug(&state, &slug).await?;
    let rows = sqlx::query_as::<_, ProgramProjectRow>(
        "SELECT p.id, p.name, p.owner_id, u.username,
            COUNT(e.id)::BIGINT AS episodes,
            COALESCE(SUM(e.human_edit_seconds), 0)::BIGINT AS human_seconds,
            COALESCE(SUM(e.agent_edit_seconds), 0)::BIGINT AS agent_seconds,
            COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds
         FROM projects p JOIN users u ON u.id = p.owner_id
         LEFT JOIN productive_episodes e ON e.project_id = p.id AND e.user_id = p.owner_id
         WHERE p.ysws_program_id = $1 AND p.deleted_at IS NULL AND p.ysws_review_opt_in = TRUE
           AND ($2 OR EXISTS (SELECT 1 FROM ysws_project_reviewers r WHERE r.project_id = p.id AND r.user_id = $3))
         GROUP BY p.id, p.name, p.owner_id, u.username ORDER BY p.name, p.id",
    )
    .bind(program.id)
    .bind(is_admin)
    .bind(reviewer_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(serde_json::json!({
            "program": program,
            "projects": rows,
        })),
    ))
}

async fn program_stats(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((slug, subject)): Path<(String, String)>,
) -> Result<impl IntoResponse, StatusCode> {
    let (reviewer_id, is_admin) = actor(&state, &headers).await?;
    let program = program_for_slug(&state, &slug).await?;
    let (user_id, username) = resolve_subject(&state, &subject).await?;
    ensure_subject_access(&state, reviewer_id, is_admin, program.id, user_id, None).await?;
    let rows = sqlx::query_as::<_, ProgramProjectRow>(
        "SELECT p.id, p.name, p.owner_id, u.username,
            COUNT(e.id)::BIGINT AS episodes,
            COALESCE(SUM(e.human_edit_seconds), 0)::BIGINT AS human_seconds,
            COALESCE(SUM(e.agent_edit_seconds), 0)::BIGINT AS agent_seconds,
            COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds
         FROM projects p JOIN users u ON u.id = p.owner_id
         LEFT JOIN productive_episodes e ON e.project_id = p.id AND e.user_id = p.owner_id
         WHERE p.owner_id = $1 AND p.ysws_program_id = $2 AND p.deleted_at IS NULL AND p.ysws_review_opt_in = TRUE
           AND ($3 OR EXISTS (SELECT 1 FROM ysws_project_reviewers r WHERE r.project_id = p.id AND r.user_id = $4))
         GROUP BY p.id, p.name, p.owner_id, u.username ORDER BY p.name, p.id",
    )
    .bind(user_id)
    .bind(program.id)
    .bind(is_admin)
    .bind(reviewer_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if rows.is_empty() {
        return Err(StatusCode::NOT_FOUND);
    }
    let project_stats: Vec<YswProjectStat> = rows
        .into_iter()
        .map(|p| YswProjectStat {
            id: p.id,
            name: p.name,
            total_seconds: p.credited_seconds,
            human_seconds: p.human_seconds,
            agent_seconds: p.agent_seconds,
            credited_seconds: p.credited_seconds,
            session_count: p.episodes,
        })
        .collect();
    let human_seconds: i64 = project_stats.iter().map(|p| p.human_seconds).sum();
    let agent_seconds: i64 = project_stats.iter().map(|p| p.agent_seconds).sum();
    let credited_seconds: i64 = project_stats.iter().map(|p| p.credited_seconds).sum();
    let response = serde_json::json!({"data": YswStats {
        username,
        user_id: user_id.to_string(),
        status: "ok",
        total_seconds: credited_seconds,
        human_seconds,
        agent_seconds,
        credited_seconds,
        projects: project_stats,
    }});
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(response),
    ))
}

async fn program_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((slug, subject)): Path<(String, String)>,
    Query(query): Query<ReviewQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    let (reviewer_id, is_admin) = actor(&state, &headers).await?;
    let program = program_for_slug(&state, &slug).await?;
    let (user_id, _) = resolve_subject(&state, &subject).await?;
    ensure_subject_access(
        &state,
        reviewer_id,
        is_admin,
        program.id,
        user_id,
        query.project_id,
    )
    .await?;
    let user = sqlx::query_as::<_, UserSummary>(
        "SELECT id, username, profile_public FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let params = (reviewer_id, is_admin, program.id, user_id, query.project_id);
    let totals = sqlx::query(
        "SELECT COUNT(*)::BIGINT AS session_count,
            COALESCE(SUM(LEAST(e.credited_seconds, e.human_edit_seconds)), 0)::BIGINT AS credited_seconds,
            COALESCE(SUM(e.human_edit_seconds), 0)::BIGINT AS human_seconds,
            COALESCE(SUM(e.agent_edit_seconds), 0)::BIGINT AS agent_seconds
         FROM productive_episodes e JOIN projects p ON p.id = e.project_id
         WHERE e.user_id = $4 AND p.ysws_program_id = $3 AND p.ysws_review_opt_in = TRUE
           AND ($2 OR EXISTS (SELECT 1 FROM ysws_project_reviewers r WHERE r.user_id = $1 AND r.project_id = p.id))
           AND ($5::BIGINT IS NULL OR p.id = $5)",
    )
    .bind(params.0).bind(params.1).bind(params.2).bind(params.3).bind(params.4)
    .fetch_one(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as usize;
    let mut sessions = sqlx::query_as::<_, SessionRow>(
        "SELECT e.id, e.project_id, p.name AS project_name, e.harness,
            (EXTRACT(EPOCH FROM e.started_at) * 1000)::BIGINT AS started_at_ms,
            (EXTRACT(EPOCH FROM e.ended_at) * 1000)::BIGINT AS ended_at_ms,
            LEAST(e.credited_seconds, e.human_edit_seconds)::BIGINT AS credited_seconds,
            COALESCE(e.human_edit_seconds, 0)::BIGINT AS human_seconds,
            COALESCE(e.agent_edit_seconds, 0)::BIGINT AS agent_seconds,
            e.activity_seconds
         FROM productive_episodes e JOIN projects p ON p.id = e.project_id
         WHERE e.user_id = $4 AND p.ysws_program_id = $3 AND p.ysws_review_opt_in = TRUE AND e.id > $6
           AND ($2 OR EXISTS (SELECT 1 FROM ysws_project_reviewers r WHERE r.user_id = $1 AND r.project_id = p.id))
           AND ($5::BIGINT IS NULL OR p.id = $5)
         ORDER BY e.id LIMIT $7",
    )
    .bind(params.0).bind(params.1).bind(params.2).bind(params.3).bind(params.4)
    .bind(query.after_id.unwrap_or(0)).bind((limit + 1) as i64)
    .fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let has_more = sessions.len() > limit;
    sessions.truncate(limit);
    let next_after_id = sessions
        .last()
        .filter(|_| has_more)
        .map(|session| session.id);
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
        "INSERT INTO ysws_review_access_log (reviewer_user_id, program_id, project_id, subject_user_id, ip_address, user_agent)
         VALUES ($1, $2, $3, $4, $5::INET, $6)",
    )
    .bind(reviewer_id).bind(program.id).bind(query.project_id).bind(user_id)
    .bind(ip).bind(user_agent)
    .execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let totals = ReviewTotals {
        session_count: totals
            .try_get("session_count")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        credited_seconds: totals
            .try_get("credited_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        human_seconds: totals
            .try_get("human_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        agent_seconds: totals
            .try_get("agent_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    };
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(ReviewExport {
            schema_version: 1,
            user,
            program,
            totals,
            sessions,
            next_after_id,
        }),
    ))
}

async fn admin_programs(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    require_admin(&state, &headers).await?;
    let rows = sqlx::query("SELECT id, slug, name FROM ysws_programs ORDER BY name, id")
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let programs = rows
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "id": row.try_get::<i64, _>("id").unwrap_or_default(),
                "slug": row.try_get::<String, _>("slug").unwrap_or_default(),
                "name": row.try_get::<String, _>("name").unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    let projects = sqlx::query(
        "SELECT p.id, p.name, p.owner_id, u.username, p.ysws_program_id, p.ysws_review_opt_in,
            COALESCE((SELECT jsonb_agg(jsonb_build_object('id', ru.id, 'username', ru.username) ORDER BY ru.username)
                      FROM ysws_project_reviewers rr JOIN users ru ON ru.id = rr.user_id WHERE rr.project_id = p.id), '[]'::jsonb) AS reviewers
         FROM projects p JOIN users u ON u.id = p.owner_id
         WHERE p.deleted_at IS NULL ORDER BY p.name, p.id LIMIT 2000",
    ).fetch_all(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let projects = projects.into_iter().map(|row| serde_json::json!({
        "id": row.try_get::<i64, _>("id").unwrap_or_default(),
        "name": row.try_get::<String, _>("name").unwrap_or_default(),
        "owner_id": row.try_get::<i64, _>("owner_id").unwrap_or_default(),
        "username": row.try_get::<String, _>("username").unwrap_or_default(),
        "ysws_program_id": row.try_get::<Option<i64>, _>("ysws_program_id").unwrap_or(None),
        "ysws_review_opt_in": row.try_get::<bool, _>("ysws_review_opt_in").unwrap_or(false),
        "reviewers": row.try_get::<serde_json::Value, _>("reviewers").unwrap_or_else(|_| serde_json::json!([])),
    })).collect::<Vec<_>>();
    let users = sqlx::query("SELECT id, username FROM users ORDER BY username LIMIT 2000")
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .into_iter()
        .map(|row| {
            serde_json::json!({
                "id": row.try_get::<i64, _>("id").unwrap_or_default(),
                "username": row.try_get::<String, _>("username").unwrap_or_default(),
            })
        })
        .collect::<Vec<_>>();
    Ok(Json(
        serde_json::json!({"programs": programs, "projects": projects, "users": users}),
    ))
}

async fn create_program(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<NewProgram>,
) -> Result<impl IntoResponse, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let slug = body.slug.trim().to_ascii_lowercase();
    let name = body.name.trim();
    if slug.is_empty()
        || slug.len() > 64
        || !slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || name.is_empty()
        || name.len() > 120
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let row = sqlx::query(
        "INSERT INTO ysws_programs (slug, name) VALUES ($1, $2) RETURNING id, slug, name",
    )
    .bind(slug)
    .bind(name)
    .fetch_one(&state.db)
    .await
    .map_err(|e| {
        if e.as_database_error()
            .is_some_and(|db| db.is_unique_violation())
        {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    let program = serde_json::json!({
        "id": row.try_get::<i64, _>("id").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        "slug": row.try_get::<String, _>("slug").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        "name": row.try_get::<String, _>("name").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    });
    audit_admin_action(
        &state,
        admin_id,
        None,
        "create_ysws_program",
        program.clone(),
        &headers,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(program)))
}

async fn set_project_program(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project_id): Path<i64>,
    Json(body): Json<ProgramProject>,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    if let Some(program_id) = body.program_id {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM ysws_programs WHERE id = $1)")
                .bind(program_id)
                .fetch_one(&state.db)
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        if !exists {
            return Err(StatusCode::NOT_FOUND);
        }
    }
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row = sqlx::query("SELECT owner_id, ysws_program_id FROM projects WHERE id = $1 AND deleted_at IS NULL FOR UPDATE")
        .bind(project_id).fetch_optional(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?.ok_or(StatusCode::NOT_FOUND)?;
    let owner_id: i64 = row
        .try_get("owner_id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let previous_program: Option<i64> = row
        .try_get("ysws_program_id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if previous_program != body.program_id {
        sqlx::query("DELETE FROM ysws_project_reviewers WHERE project_id = $1")
            .bind(project_id)
            .execute(&mut *tx)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    sqlx::query("UPDATE projects SET ysws_program_id = $2, ysws_review_opt_in = CASE WHEN ysws_program_id IS DISTINCT FROM $2 THEN FALSE ELSE ysws_review_opt_in END WHERE id = $1")
        .bind(project_id).bind(body.program_id).execute(&mut *tx).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    audit_admin_action(&state, admin_id, Some(owner_id), "set_ysws_project", serde_json::json!({"project_id":project_id,"previous_program_id":previous_program,"program_id":body.program_id}), &headers).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn assign_reviewer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((program_id, project_id, reviewer_id)): Path<(i64, i64, i64)>,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let project_valid: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM projects WHERE id = $1 AND ysws_program_id = $2 AND ysws_review_opt_in = TRUE AND deleted_at IS NULL)")
        .bind(project_id).bind(program_id).fetch_one(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !project_valid {
        return Err(StatusCode::NOT_FOUND);
    }
    let result = sqlx::query("INSERT INTO ysws_project_reviewers (user_id, project_id, assigned_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(reviewer_id).bind(project_id).bind(admin_id).execute(&state.db).await.map_err(|_| StatusCode::NOT_FOUND)?;
    if result.rows_affected() > 0 {
        audit_admin_action(
            &state,
            admin_id,
            Some(reviewer_id),
            "assign_ysws_reviewer",
            serde_json::json!({"program_id":program_id,"project_id":project_id}),
            &headers,
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_reviewer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((program_id, project_id, reviewer_id)): Path<(i64, i64, i64)>,
) -> Result<StatusCode, StatusCode> {
    let admin_id = require_admin(&state, &headers).await?;
    let result = sqlx::query("DELETE FROM ysws_project_reviewers r USING projects p WHERE r.user_id = $1 AND r.project_id = p.id AND p.id = $2 AND p.ysws_program_id = $3")
        .bind(reviewer_id).bind(project_id).bind(program_id).execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if result.rows_affected() > 0 {
        audit_admin_action(
            &state,
            admin_id,
            Some(reviewer_id),
            "remove_ysws_reviewer",
            serde_json::json!({"program_id":program_id,"project_id":project_id}),
            &headers,
        )
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct AccessLogQuery {
    after_id: Option<i64>,
    limit: Option<u32>,
}

async fn review_access_log(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<AccessLogQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    require_admin(&state, &headers).await?;
    let limit = query.limit.unwrap_or(100).clamp(1, 500) as i64;
    let rows = sqlx::query(
        "SELECT l.id, l.accessed_at::TEXT AS accessed_at, l.ip_address::TEXT AS ip_address, l.user_agent,
                reviewer.username AS reviewer_username, subject.username AS subject_username,
                p.slug AS program_slug, p.name AS program_name, project.name AS project_name
         FROM ysws_review_access_log l
         JOIN users reviewer ON reviewer.id = l.reviewer_user_id
         JOIN users subject ON subject.id = l.subject_user_id
         JOIN ysws_programs p ON p.id = l.program_id
         LEFT JOIN projects project ON project.id = l.project_id
         WHERE l.id < $1 ORDER BY l.id DESC LIMIT $2",
    )
    .bind(query.after_id.unwrap_or(i64::MAX))
    .bind(limit + 1)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let has_more = rows.len() as i64 > limit;
    let entries = rows.into_iter().take(limit as usize).map(|row| {
        Ok(serde_json::json!({
            "id": row.try_get::<i64, _>("id").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "accessed_at": row.try_get::<String, _>("accessed_at").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "ip_address": row.try_get::<Option<String>, _>("ip_address").unwrap_or(None),
            "user_agent": row.try_get::<Option<String>, _>("user_agent").unwrap_or(None),
            "reviewer": row.try_get::<String, _>("reviewer_username").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "subject": row.try_get::<String, _>("subject_username").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "program": row.try_get::<String, _>("program_name").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "program_slug": row.try_get::<String, _>("program_slug").map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            "project": row.try_get::<Option<String>, _>("project_name").unwrap_or(None),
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
        Json(serde_json::json!({"entries":entries,"next_after_id":next_after_id})),
    ))
}

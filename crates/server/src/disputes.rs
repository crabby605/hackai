#![forbid(unsafe_code)]

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::AppState;

#[derive(Clone, Copy)]
struct Actor {
    id: i64,
    admin: bool,
}

#[derive(Clone, Copy)]
struct ProjectAccess {
    owner: bool,
    staff: bool,
}

#[derive(Serialize)]
struct DisputeListItem {
    id: i64,
    project_id: i64,
    project_name: String,
    program_name: Option<String>,
    owner_username: String,
    subject: String,
    status: String,
    updated_at: String,
    latest_message: Option<String>,
    latest_author_username: Option<String>,
    is_owner: bool,
}

#[derive(Serialize)]
struct AvailableProject {
    id: i64,
    name: String,
    program_name: Option<String>,
    owner_username: String,
    is_owner: bool,
    can_start_discussion: bool,
}

#[derive(Serialize)]
struct Message {
    id: i64,
    author_id: i64,
    author_username: String,
    body: String,
    created_at: String,
    mine: bool,
}

#[derive(Deserialize)]
struct NewDispute {
    project_id: i64,
    subject: String,
    message: String,
}

#[derive(Deserialize)]
struct NewMessage {
    message: String,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/disputes", get(list_disputes).post(create_dispute))
        .route("/api/v1/disputes/projects", get(available_projects))
        .route("/api/v1/disputes/{id}/messages", get(messages).post(reply))
        .route("/api/v1/disputes/{id}/resolve", post(resolve))
}

async fn actor(state: &AppState, headers: &HeaderMap) -> Result<Actor, StatusCode> {
    let subject = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query("SELECT id, is_admin, is_ultra_admin FROM users WHERE auth_subject = $1")
        .bind(subject)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Actor {
        id: row
            .try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        admin: row.try_get::<bool, _>("is_admin").unwrap_or(false)
            || row.try_get::<bool, _>("is_ultra_admin").unwrap_or(false),
    })
}

async fn project_access(
    state: &AppState,
    project_id: i64,
    actor: Actor,
) -> Result<ProjectAccess, StatusCode> {
    let row = sqlx::query(
        "SELECT p.owner_id = $2 AS is_owner,
                ($3 OR EXISTS (
                    SELECT 1 FROM ysws_reviewer_access r
                    WHERE r.project_id = p.id AND r.user_id = $2 AND p.ysws_review_opt_in
                )) AS is_staff
         FROM projects p
         WHERE p.id = $1 AND p.deleted_at IS NULL",
    )
    .bind(project_id)
    .bind(actor.id)
    .bind(actor.admin)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let access = ProjectAccess {
        owner: row.try_get("is_owner").unwrap_or(false),
        staff: row.try_get("is_staff").unwrap_or(false),
    };
    if !access.owner && !access.staff {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(access)
}

async fn dispute_project_id(state: &AppState, dispute_id: i64) -> Result<i64, StatusCode> {
    sqlx::query_scalar("SELECT project_id FROM project_disputes WHERE id = $1")
        .bind(dispute_id)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)
}

async fn list_disputes(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<DisputeListItem>>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT d.id, p.id AS project_id, p.name AS project_name, yp.name AS program_name,
                owner.username AS owner_username, d.subject, d.status,
                d.updated_at::TEXT AS updated_at, p.owner_id = $1 AS is_owner,
                latest.body AS latest_message, latest_author.username AS latest_author_username
         FROM project_disputes d
         JOIN projects p ON p.id = d.project_id
         JOIN users owner ON owner.id = p.owner_id
         LEFT JOIN ysws_programs yp ON yp.id = p.ysws_program_id
         LEFT JOIN LATERAL (
             SELECT m.body, m.author_user_id FROM project_dispute_messages m
             WHERE m.dispute_id = d.id ORDER BY m.created_at DESC, m.id DESC LIMIT 1
         ) latest ON TRUE
         LEFT JOIN users latest_author ON latest_author.id = latest.author_user_id
         WHERE p.deleted_at IS NULL AND (
             p.owner_id = $1 OR $2 OR EXISTS (
                 SELECT 1 FROM ysws_reviewer_access r
                 WHERE r.project_id = p.id AND r.user_id = $1 AND p.ysws_review_opt_in
             )
         )
         ORDER BY d.updated_at DESC, d.id DESC LIMIT 500",
    )
    .bind(actor.id)
    .bind(actor.admin)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    rows.into_iter()
        .map(|row| {
            Ok(DisputeListItem {
                id: row
                    .try_get("id")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                project_id: row
                    .try_get("project_id")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                project_name: row
                    .try_get("project_name")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                program_name: row
                    .try_get("program_name")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                owner_username: row
                    .try_get("owner_username")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                subject: row
                    .try_get("subject")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                status: row
                    .try_get("status")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                updated_at: row
                    .try_get("updated_at")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                latest_message: row
                    .try_get("latest_message")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                latest_author_username: row
                    .try_get("latest_author_username")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                is_owner: row
                    .try_get("is_owner")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()
        .map(Json)
}

async fn available_projects(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<AvailableProject>>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let rows = sqlx::query(
        "SELECT p.id, p.name, yp.name AS program_name, owner.username AS owner_username,
                p.owner_id = $1 AS is_owner,
                ($2 OR EXISTS (SELECT 1 FROM ysws_reviewer_access r WHERE r.project_id = p.id AND r.user_id = $1 AND p.ysws_review_opt_in)) AS can_start_discussion
         FROM projects p JOIN users owner ON owner.id = p.owner_id
         LEFT JOIN ysws_programs yp ON yp.id = p.ysws_program_id
         WHERE p.deleted_at IS NULL AND (
             p.owner_id = $1 OR $2 OR EXISTS (
                 SELECT 1 FROM ysws_reviewer_access r
                 WHERE r.project_id = p.id AND r.user_id = $1 AND p.ysws_review_opt_in
             )
         )
         ORDER BY p.name LIMIT 1000",
    )
    .bind(actor.id)
    .bind(actor.admin)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    rows.into_iter()
        .map(|row| {
            Ok(AvailableProject {
                id: row
                    .try_get("id")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                name: row
                    .try_get("name")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                program_name: row
                    .try_get("program_name")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                owner_username: row
                    .try_get("owner_username")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                is_owner: row
                    .try_get("is_owner")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                can_start_discussion: row.try_get("can_start_discussion").unwrap_or(false),
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()
        .map(Json)
}

fn clean_text(value: String, max: usize) -> Result<String, StatusCode> {
    let value = value.trim().to_owned();
    if value.is_empty() || value.chars().count() > max {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok(value)
}

async fn create_dispute(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<NewDispute>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let access = project_access(&state, request.project_id, actor).await?;
    if !access.staff {
        return Err(StatusCode::FORBIDDEN);
    }
    let subject = clean_text(request.subject, 160)?;
    let body = clean_text(request.message, 5000)?;
    let status = "waiting_on_builder";
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let dispute_id: i64 = sqlx::query_scalar(
        "INSERT INTO project_disputes (project_id, created_by_user_id, subject, status)
         VALUES ($1, $2, $3, $4) RETURNING id",
    )
    .bind(request.project_id)
    .bind(actor.id)
    .bind(subject)
    .bind(status)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("INSERT INTO project_dispute_messages (dispute_id, author_user_id, body) VALUES ($1, $2, $3)")
        .bind(dispute_id).bind(actor.id).bind(body).execute(&mut *tx).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"id": dispute_id})))
}

async fn messages(
    State(state): State<AppState>,
    Path(dispute_id): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<Vec<Message>>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let project_id = dispute_project_id(&state, dispute_id).await?;
    project_access(&state, project_id, actor).await?;
    let rows = sqlx::query(
        "SELECT m.id, m.author_user_id, u.username AS author_username,
                m.body, m.created_at::TEXT AS created_at
         FROM project_dispute_messages m JOIN users u ON u.id = m.author_user_id
         WHERE m.dispute_id = $1 ORDER BY m.created_at ASC, m.id ASC LIMIT 1000",
    )
    .bind(dispute_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    rows.into_iter()
        .map(|row| {
            let author_id: i64 = row
                .try_get("author_user_id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            Ok(Message {
                id: row
                    .try_get("id")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                author_id,
                author_username: row
                    .try_get("author_username")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                body: row
                    .try_get("body")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                created_at: row
                    .try_get("created_at")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                mine: author_id == actor.id,
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()
        .map(Json)
}

async fn reply(
    State(state): State<AppState>,
    Path(dispute_id): Path<i64>,
    headers: HeaderMap,
    Json(request): Json<NewMessage>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let project_id = dispute_project_id(&state, dispute_id).await?;
    let access = project_access(&state, project_id, actor).await?;
    let body = clean_text(request.message, 5000)?;
    let status = if access.owner {
        "waiting_on_reviewer"
    } else {
        "waiting_on_builder"
    };
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("INSERT INTO project_dispute_messages (dispute_id, author_user_id, body) VALUES ($1, $2, $3)")
        .bind(dispute_id).bind(actor.id).bind(body).execute(&mut *tx).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("UPDATE project_disputes SET status = $2, updated_at = now() WHERE id = $1")
        .bind(dispute_id)
        .bind(status)
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"ok": true, "status": status})))
}

async fn resolve(
    State(state): State<AppState>,
    Path(dispute_id): Path<i64>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let actor = actor(&state, &headers).await?;
    let project_id = dispute_project_id(&state, dispute_id).await?;
    let access = project_access(&state, project_id, actor).await?;
    if !access.staff || access.owner {
        return Err(StatusCode::FORBIDDEN);
    }
    sqlx::query(
        "UPDATE project_disputes SET status = 'resolved', updated_at = now() WHERE id = $1",
    )
    .bind(dispute_id)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"ok": true, "status": "resolved"})))
}

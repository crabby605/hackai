#![forbid(unsafe_code)]

// Keep Cargo's dependency graph aware of the newest embedded SQLx migration.
const _: &str = include_str!("../migrations/0052_human_only_credit.sql");
const _: &str = include_str!("../migrations/0053_credit_cannot_exceed_human_time.sql");
const _: &str = include_str!("../migrations/0054_pre_initialization_review.sql");
const _: &str = include_str!("../migrations/0058_ysws_program_reviewers.sql");
const _: &str = include_str!("../migrations/0059_ultra_admin.sql");
const _: &str = include_str!("../migrations/0060_slack_status.sql");
const _: &str = include_str!("../migrations/0061_recoverable_api_keys.sql");
const _: &str = include_str!("../migrations/0062_project_disputes.sql");
const _: &str = include_str!("../migrations/0063_ysws_catalog_source.sql");
const _: &str = include_str!("../migrations/0064_multi_device_cli_credentials.sql");
const _: &str = include_str!("../migrations/0065_admin_audit_log_compat.sql");
const _: &str = include_str!("../migrations/0070_project_sync_names.sql");
const _: &str = include_str!("../migrations/0071_server_credit.sql");
const _: &str = include_str!("../migrations/0072_hackatime_credit.sql");
const _: &str = include_str!("../migrations/0073_timeline_fingerprint.sql");
const _: &str = include_str!("../migrations/0074_session_overlap.sql");

mod admin;
mod annotations;
mod auth;
mod cli;
mod coach;
mod credit;
mod disputes;
mod evidence;
mod exports;
mod hackatime;
mod ingest;
mod modules;
mod openapi;
mod policy;
mod rate_limit;
mod risk;
mod rollups;
mod slack_status;
mod sse;
mod sync;
mod ysws;

use axum::{
    BoxError, Router,
    http::{HeaderValue, Method, StatusCode, header},
    routing::get,
};
use sqlx::{PgPool, Row};
use std::time::Duration;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

#[derive(Clone)]
struct AppState {
    db: PgPool,
    auth: crate::auth::AuthState,
    sse_hub: crate::sse::SseHub,
}

async fn get_user_id(db: &PgPool, sub: &str) -> Result<i64, sqlx::Error> {
    let row = sqlx::query("SELECT id FROM users WHERE auth_subject = $1")
        .bind(sub)
        .fetch_optional(db)
        .await?;
    row.ok_or(sqlx::Error::RowNotFound)?.try_get("id")
}

const MAX_REQUEST_BYTES: usize = 5 * 1024 * 1024;

#[tokio::main]
async fn main() -> Result<(), BoxError> {
    let database_url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL must be set")?;
    let db = PgPool::connect(&database_url).await?;
    sqlx::migrate!("./migrations").run(&db).await?;

    let auth_state = crate::auth::AuthState::new().await.unwrap_or_else(|e| {
        eprintln!("Auth init failed (running without OIDC): {e}");
        crate::auth::AuthState::disabled()
    });

    let state = AppState {
        db,
        auth: auth_state,
        sse_hub: crate::sse::SseHub::new(),
    };

    let mut cors_origins = vec![HeaderValue::from_static("http://localhost:3001")];
    if let Some(frontend_origin) = std::env::var("FRONTEND_URL")
        .ok()
        .and_then(|value| reqwest::Url::parse(value.trim()).ok())
        .filter(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.path() == "/"
                && url.query().is_none()
                && url.fragment().is_none()
        })
        .and_then(|url| HeaderValue::from_str(&url.origin().ascii_serialization()).ok())
    {
        cors_origins.push(frontend_origin);
    }

    let cors = CorsLayer::new()
        .allow_origin(cors_origins)
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION]);

    let app = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .merge(auth::auth_routes())
        .merge(cli::routes())
        .merge(sync::routes())
        .merge(ingest::routes())
        .merge(hackatime::routes())
        .merge(evidence::routes())
        .merge(exports::routes())
        .merge(policy::routes())
        .merge(admin::routes())
        .merge(disputes::routes())
        .merge(ysws::routes())
        .merge(slack_status::routes())
        .merge(coach::routes())
        .merge(risk::routes())
        .merge(rollups::routes())
        .merge(sse::routes())
        .merge(annotations::routes())
        .merge(modules::projects::routes())
        .merge(modules::community::routes())
        .merge(modules::dashboard::routes())
        .merge(modules::episodes::routes())
        .merge(modules::struggles::routes())
        .merge(openapi::routes())
        .layer(axum::middleware::from_fn_with_state(
            rate_limit::RateLimiter::default(),
            rate_limit::enforce,
        ))
        .layer(cors.expose_headers([header::RETRY_AFTER]))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ))
        .layer(axum::extract::DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BYTES))
        .with_state(state);

    let bind_address =
        std::env::var("HACKAI_BIND_ADDRESS").unwrap_or_else(|_| "0.0.0.0:3000".into());
    let listener = tokio::net::TcpListener::bind(bind_address).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}

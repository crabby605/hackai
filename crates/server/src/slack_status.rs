#![forbid(unsafe_code)]

use axum::{
    Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::AppState;

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct SlackAccessResponse {
    ok: bool,
    authed_user: Option<SlackAuthedUser>,
}

#[derive(Deserialize)]
struct SlackAuthedUser {
    id: String,
    access_token: String,
}

#[derive(Serialize)]
struct ConnectionStatus {
    available: bool,
    connected: bool,
}

fn encryption_key() -> Result<aead::LessSafeKey, StatusCode> {
    let encoded = std::env::var("HACKAI_SLACK_TOKEN_ENCRYPTION_KEY")
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let unbound = aead::UnboundKey::new(&aead::AES_256_GCM, &bytes)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(aead::LessSafeKey::new(unbound))
}

fn redirect_uri() -> Result<String, StatusCode> {
    let base = std::env::var("HACKAI_PUBLIC_URL").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let url = reqwest::Url::parse(&base).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(format!(
        "{}/api/v1/me/slack/callback",
        url.as_str().trim_end_matches('/')
    ))
}

async fn current_user(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(i64, Option<String>), StatusCode> {
    let subject = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query("SELECT id, slack_id FROM users WHERE auth_subject = $1")
        .bind(subject)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    Ok((
        row.try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        row.try_get("slack_id").ok(),
    ))
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/me/slack/status", get(status))
        .route("/api/v1/me/slack/connect", get(connect))
        .route("/api/v1/me/slack/callback", get(callback))
        .route("/api/v1/me/slack/disconnect", post(disconnect))
}

async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ConnectionStatus>, StatusCode> {
    let (user_id, _) = current_user(&state, &headers).await?;
    let available = std::env::var("SLACK_CLIENT_ID").is_ok()
        && std::env::var("SLACK_CLIENT_SECRET").is_ok()
        && encryption_key().is_ok()
        && redirect_uri().is_ok();
    let connected = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM slack_status_connections WHERE user_id = $1)",
    )
    .bind(user_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(ConnectionStatus {
        available,
        connected,
    }))
}

async fn connect(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Redirect, StatusCode> {
    let (user_id, slack_id) = current_user(&state, &headers).await?;
    if slack_id.is_none() {
        return Err(StatusCode::PRECONDITION_FAILED);
    }
    let client_id =
        std::env::var("SLACK_CLIENT_ID").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let _ = encryption_key()?;
    let callback = redirect_uri()?;
    let mut state_value = [0_u8; 32];
    SystemRandom::new()
        .fill(&mut state_value)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let state_value = hex::encode(state_value);
    let state_hash = Sha256::digest(state_value.as_bytes());
    sqlx::query("DELETE FROM slack_status_oauth_states WHERE expires_at < NOW()")
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("INSERT INTO slack_status_oauth_states (state_hash, user_id, expires_at) VALUES ($1, $2, NOW() + INTERVAL '10 minutes')")
        .bind(state_hash.as_slice()).bind(user_id).execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut url = reqwest::Url::parse("https://slack.com/oauth/v2/authorize")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    url.query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("user_scope", "users.profile:write")
        .append_pair("redirect_uri", &callback)
        .append_pair("state", &state_value);
    Ok(Redirect::to(url.as_str()))
}

async fn callback(
    State(state): State<AppState>,
    Query(query): Query<CallbackQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    if query.error.is_some() {
        return Ok(Redirect::to("/settings?slack=cancelled"));
    }
    let code = query.code.ok_or(StatusCode::BAD_REQUEST)?;
    let state_value = query.state.ok_or(StatusCode::BAD_REQUEST)?;
    if state_value.len() != 64 || !state_value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let hash = Sha256::digest(state_value.as_bytes());
    let user_id = sqlx::query_scalar::<_, i64>("DELETE FROM slack_status_oauth_states WHERE state_hash = $1 AND expires_at > NOW() RETURNING user_id")
        .bind(hash.as_slice()).fetch_optional(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::BAD_REQUEST)?;
    let client_id =
        std::env::var("SLACK_CLIENT_ID").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let client_secret =
        std::env::var("SLACK_CLIENT_SECRET").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let callback = redirect_uri()?;
    let response = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .post("https://slack.com/api/oauth.v2.access")
        .form(&[
            ("client_id", client_id.as_str()),
            ("client_secret", client_secret.as_str()),
            ("code", code.as_str()),
            ("redirect_uri", callback.as_str()),
        ])
        .send()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .error_for_status()
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .json::<SlackAccessResponse>()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !response.ok {
        return Err(StatusCode::BAD_GATEWAY);
    }
    let authed = response.authed_user.ok_or(StatusCode::BAD_GATEWAY)?;
    let expected_slack_id: Option<String> =
        sqlx::query_scalar("SELECT slack_id FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::UNAUTHORIZED)?;
    if expected_slack_id.as_deref() != Some(authed.id.as_str()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let key = encryption_key()?;
    let mut nonce_bytes = [0_u8; 12];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);
    let mut ciphertext = authed.access_token.into_bytes();
    key.seal_in_place_append_tag(
        nonce,
        aead::Aad::from(b"hackai-slack-user-token-v1"),
        &mut ciphertext,
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("INSERT INTO slack_status_connections (user_id, slack_user_id, access_token_ciphertext, access_token_nonce) VALUES ($1, $2, $3, $4) ON CONFLICT (user_id) DO UPDATE SET slack_user_id = EXCLUDED.slack_user_id, access_token_ciphertext = EXCLUDED.access_token_ciphertext, access_token_nonce = EXCLUDED.access_token_nonce, updated_at = NOW()")
        .bind(user_id).bind(authed.id).bind(ciphertext).bind(nonce_bytes.as_slice())
        .execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Redirect::to("/settings?slack=connected"))
}

async fn disconnect(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, StatusCode> {
    let (user_id, _) = current_user(&state, &headers).await?;
    clear_status(&state, user_id).await;
    sqlx::query("DELETE FROM slack_status_connections WHERE user_id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_status(state: &AppState, user_id: i64) {
    let Some((ciphertext, nonce_bytes)) = sqlx::query_as::<_, (Vec<u8>, Vec<u8>)>(
        "SELECT access_token_ciphertext, access_token_nonce FROM slack_status_connections WHERE user_id = $1",
    ).bind(user_id).fetch_optional(&state.db).await.ok().flatten() else { return; };
    let Ok(key) = encryption_key() else {
        return;
    };
    let Ok(nonce_bytes) = <&[u8; 12]>::try_from(nonce_bytes.as_slice()) else {
        return;
    };
    let nonce = aead::Nonce::assume_unique_for_key(*nonce_bytes);
    let mut plaintext = ciphertext;
    let Ok(token_bytes) = key.open_in_place(
        nonce,
        aead::Aad::from(b"hackai-slack-user-token-v1"),
        &mut plaintext,
    ) else {
        return;
    };
    let Ok(token) = std::str::from_utf8(token_bytes) else {
        return;
    };
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(3))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return;
    };
    let _ = client.post("https://slack.com/api/users.profile.set").bearer_auth(token)
        .json(&serde_json::json!({"profile":{"status_text":"","status_emoji":"","status_expiration":0}}))
        .send().await;
}

/// Best-effort status refresh after sync. Slack errors never fail the data sync.
pub(crate) async fn update_after_sync(
    state: &AppState,
    user_id: i64,
    project_id: i64,
    since_ms: i64,
) {
    let (Some(key), Some((ciphertext, nonce_bytes))) = (
        encryption_key().ok(),
        sqlx::query_as::<_, (Vec<u8>, Vec<u8>)>("UPDATE slack_status_connections SET last_status_at = NOW() WHERE user_id = $1 AND (last_status_at IS NULL OR last_status_at < NOW() - INTERVAL '60 seconds') RETURNING access_token_ciphertext, access_token_nonce")
            .bind(user_id).fetch_optional(&state.db).await.ok().flatten(),
    ) else { return; };
    let Ok(nonce_slice) = <&[u8; 12]>::try_from(nonce_bytes.as_slice()) else {
        return;
    };
    let nonce = aead::Nonce::assume_unique_for_key(*nonce_slice);
    let mut plaintext = ciphertext;
    let Ok(token_bytes) = key.open_in_place(
        nonce,
        aead::Aad::from(b"hackai-slack-user-token-v1"),
        &mut plaintext,
    ) else {
        return;
    };
    let Ok(token) = std::str::from_utf8(token_bytes) else {
        return;
    };
    let row = sqlx::query("SELECT p.name FROM projects p WHERE p.id = $1 AND p.owner_id = $2 AND p.deleted_at IS NULL")
        .bind(project_id).bind(user_id).fetch_optional(&state.db).await;
    let Ok(Some(row)) = row else {
        return;
    };
    let Ok(project) = row.try_get::<String, _>("name") else {
        return;
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64;
    let elapsed = format_elapsed(now_ms.saturating_sub(since_ms).max(0));
    let status_text = format!(
        "Working on {} since {}",
        project.chars().take(60).collect::<String>(),
        elapsed
    );
    let expiration = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_add(7200);
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return;
    };
    let _ = client.post("https://slack.com/api/users.profile.set").bearer_auth(token)
        .json(&serde_json::json!({"profile":{"status_text":status_text,"status_emoji":":computer:","status_expiration":expiration}}))
        .send().await;
}

fn format_elapsed(elapsed_ms: i64) -> String {
    let total_minutes = elapsed_ms / 60_000;
    let hours = total_minutes / 60;
    let minutes = total_minutes % 60;
    if hours == 0 {
        format!("{minutes}m")
    } else if minutes == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {minutes}m")
    }
}

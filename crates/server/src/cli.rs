#![forbid(unsafe_code)]

//! CLI browser pairing flow (device authorization grant).
//!
//! POST /api/v1/cli/pairings        — CLI creates a short-lived pairing, no auth.
//! POST /api/v1/cli/pairings/complete — browser session approves a user_code and
//!                                        an installation token (api_keys) is created.
//! POST /api/v1/cli/pairings/status — CLI polls with its device secret in the body.

use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::Json,
    routing::{get, post},
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as base64_engine;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::Row;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::{AppState, get_user_id};

const PAIRING_TTL_SECS: i64 = 1800;
const USER_CODE_LEN: usize = 8;
const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route(hackai_schema::routes::PAIR, post(create_pairing))
        .route("/api/v1/cli/pairings/complete", post(complete_pairing))
        .route(hackai_schema::routes::PAIR_STATUS, post(pairing_status))
        .route(hackai_schema::routes::UPLOAD_KEY, post(enroll_upload_key))
        .route("/api/v1/me/devices", get(list_devices))
        .route(hackai_schema::routes::ME, get(me))
        .route("/api/v1/me/username", post(claim_username))
        .route("/api/v1/me/profile", post(set_profile))
        .route(
            "/api/v1/me/username-availability/{username}",
            get(username_availability),
        )
        .route("/api/v1/me/api-key", get(api_key).post(rotate_api_key))
        .route("/api/v1/me/api-key/reveal", post(reveal_api_key))
}

/// Bind a client-generated upload verification key to the exact bearer token
/// used for token-based CLI login. Browser pairing uses the same DB binding.
async fn enroll_upload_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty() && token.len() <= 8192)
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let public_key = headers
        .get("x-hackai-upload-key")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| base64_engine.decode(value).ok())
        .filter(|key| key.len() == 1952)
        .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    let token_hash = Sha256::digest(token.as_bytes());
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let enrolled = sqlx::query_scalar::<_, i64>(
        "UPDATE api_keys AS k SET upload_public_key = $1 FROM users AS u \
         WHERE k.user_id = u.id AND k.token_hash = $2 AND k.revoked_at IS NULL \
           AND NOT (u.banned AND (u.banned_until IS NULL OR u.banned_until > now())) \
         RETURNING k.user_id",
    )
    .bind(&public_key)
    .bind(token_hash.as_slice())
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let Some(user_id) = enrolled else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let existing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM api_key_upload_keys WHERE token_hash = $1 AND public_key = $2)",
    )
    .bind(token_hash.as_slice())
    .bind(&public_key)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let key_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM api_key_upload_keys WHERE token_hash = $1")
            .bind(token_hash.as_slice())
            .fetch_one(&mut *tx)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !existing && key_count >= 32 {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    sqlx::query(
        "INSERT INTO api_key_upload_keys (token_hash, public_key) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(token_hash.as_slice())
    .bind(public_key)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    sqlx::query("UPDATE api_keys SET last_used_at = now() WHERE user_id = $1 AND token_hash = $2")
        .bind(user_id)
        .bind(token_hash.as_slice())
        .execute(&mut *tx)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "upload_signing": true })))
}

async fn list_devices(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let rows = sqlx::query(
        r#"
        SELECT k.id, k.device_name,
               to_char(k.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at,
               to_char(k.last_used_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS last_used_at,
               (k.upload_public_key IS NOT NULL) AS upload_signing
        FROM api_keys k JOIN users u ON u.id = k.user_id
        WHERE u.auth_subject = $1 AND k.revoked_at IS NULL
        ORDER BY k.last_used_at DESC NULLS LAST, k.created_at DESC
        "#,
    )
    .bind(sub)
    .fetch_all(&state.db)
    .await
    .map_err(|error| {
        eprintln!("Could not list signed-in devices: {error}");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let devices = rows
        .into_iter()
        .map(|row| serde_json::json!({
            "id": row.try_get::<i64, _>("id").ok(),
            "name": row.try_get::<String, _>("device_name").unwrap_or_else(|_| "HackAI client".to_owned()),
            "created_at": row.try_get::<String, _>("created_at").ok(),
            "last_used_at": row.try_get::<Option<String>, _>("last_used_at").ok().flatten(),
            "upload_signing": row.try_get::<bool, _>("upload_signing").unwrap_or(false),
        }))
        .collect::<Vec<_>>();
    Ok(Json(serde_json::json!({ "devices": devices })))
}

#[derive(Deserialize)]
pub struct CompleteBody {
    pub code: String,
}

#[derive(Deserialize)]
pub struct PairingStatusBody {
    pub device_code: String,
    #[serde(default)]
    pub retryable_delivery: bool,
    pub received_token_sha256: Option<String>,
}

/// Public profile of the currently authenticated user. Fields mirror what the
/// Next.js frontend expects from GET /api/v1/me.
#[derive(Clone, Debug, Serialize)]
pub struct Me {
    pub needs_username: bool,
    pub id: String,
    pub username: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    pub slack_id: Option<String>,
    pub avatar_url: Option<String>,
    pub country_code: Option<String>,
    pub profile_public: bool,
    pub leaderboard_opt_out: bool,
    pub is_admin: bool,
    pub is_ultra_admin: bool,
    pub is_program_reviewer: bool,
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

pub(crate) fn issue_token() -> (String, Vec<u8>) {
    let mut hasher = Sha256::new();
    hasher.update(Uuid::new_v4().to_string().as_bytes());
    hasher.update(now_secs().to_string().as_bytes());
    let digest = hasher.finalize();
    let token = format!("hak_{}", base64_engine.encode(digest.as_slice()));
    let token_hash = Sha256::digest(token.as_bytes());
    (token, token_hash.as_slice().to_vec())
}

fn api_key_encryption_key() -> Result<aead::LessSafeKey, StatusCode> {
    let encoded = std::env::var("HACKAI_API_KEY_ENCRYPTION_KEY")
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let bytes = base64_engine
        .decode(encoded)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, &bytes)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(aead::LessSafeKey::new(key))
}

pub(crate) fn encrypt_api_token(token: &str) -> Result<(Vec<u8>, Vec<u8>), StatusCode> {
    let key = api_key_encryption_key()?;
    let mut nonce_bytes = [0_u8; 12];
    SystemRandom::new()
        .fill(&mut nonce_bytes)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let nonce = aead::Nonce::assume_unique_for_key(nonce_bytes);
    let mut ciphertext = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(
        nonce,
        aead::Aad::from(b"hackai-api-key-v1"),
        &mut ciphertext,
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((ciphertext, nonce_bytes.to_vec()))
}

pub(crate) fn decrypt_api_token(
    ciphertext: Vec<u8>,
    nonce_bytes: Vec<u8>,
    expected_hash: Vec<u8>,
) -> Result<String, StatusCode> {
    let nonce = <&[u8; 12]>::try_from(nonce_bytes.as_slice())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let key = api_key_encryption_key()?;
    let mut plaintext = ciphertext;
    let bytes = key
        .open_in_place(
            aead::Nonce::assume_unique_for_key(*nonce),
            aead::Aad::from(b"hackai-api-key-v1"),
            &mut plaintext,
        )
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = std::str::from_utf8(bytes).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let actual_hash = Sha256::digest(token.as_bytes());
    if actual_hash.as_slice() != expected_hash.as_slice() {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    Ok(token.to_owned())
}

/// Short, unambiguous user code derived from the device code (no rand dependency).
fn user_code(device_code: &str) -> String {
    let digest = Sha256::digest(device_code.as_bytes());
    (0..USER_CODE_LEN)
        .map(|index| ALPHABET[(digest.as_slice()[index] % ALPHABET.len() as u8) as usize] as char)
        .collect()
}

async fn create_pairing(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let upload_key = headers
        .get("x-hackai-upload-key")
        .map(|value| {
            let bytes = value
                .to_str()
                .ok()
                .and_then(|key| base64_engine.decode(key).ok())
                .filter(|key| key.len() == 1952)
                .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
            Ok::<_, StatusCode>(bytes)
        })
        .transpose()?;
    let device_name = headers
        .get("x-hackai-device-name")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| {
            !value.is_empty() && value.len() <= 64 && !value.chars().any(char::is_control)
        })
        .unwrap_or("HackAI CLI");
    let public_url = std::env::var("HACKAI_PUBLIC_URL")
        .or_else(|_| std::env::var("FRONTEND_URL"))
        .ok()
        .filter(|url| !url.trim().is_empty())
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    sqlx::query("UPDATE cli_pairings SET pending_token = NULL WHERE expires_at <= now() AND pending_token IS NOT NULL")
        .execute(&state.db).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let device_code = Uuid::new_v4().to_string();
    let code = user_code(&device_code);
    let expires_at = (now_secs() + PAIRING_TTL_SECS) as f64;

    sqlx::query(
        "INSERT INTO cli_pairings (device_code, user_code, expires_at, upload_public_key, device_name) \
         VALUES ($1, $2, to_timestamp($3), $4, $5)",
    )
    .bind(&device_code)
    .bind(&code)
    .bind(expires_at)
    .bind(&upload_key)
    .bind(device_name)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "device_code": device_code,
        "user_code": code,
        "verification_uri": format!("{}/cli/pair?code={code}", public_url.trim_end_matches('/')),
        "upload_signing": upload_key.is_some(),
        "expires_in": PAIRING_TTL_SECS,
    })))
}

async fn complete_pairing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CompleteBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if headers.contains_key(axum::http::header::AUTHORIZATION) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_row = sqlx::query("SELECT id FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id: i64 = user_row
        .try_get("id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let code = body.code.trim();
    if code.is_empty() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    // A refresh or double-click after approval is harmless. Never mint a second
    // installation key for the same device authorization.
    if let Some(existing) = sqlx::query(
        "SELECT status FROM cli_pairings WHERE user_code = $1 AND status IN ('approved', 'consumed')",
    )
    .bind(code)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        let status: String = existing
            .try_get("status")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(Json(serde_json::json!({ "status": status })));
    }

    let (token, token_hash) = issue_token();
    let (token_ciphertext, token_nonce) = encrypt_api_token(&token)?;

    // Keep the durable hash, plus a short-lived handoff value for the polling
    // CLI. pairing_status atomically clears the handoff on first consumption.
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let approved = sqlx::query(
        "UPDATE cli_pairings \
             SET user_id = $1, status = 'approved', completed_at = now(), token_hash = $2, pending_token = $3 \
           WHERE user_code = $4 AND status = 'pending' AND expires_at > now() \
           RETURNING upload_public_key, device_name",
    )
    .bind(user_id)
    .bind(token_hash.as_slice())
    .bind(&token)
    .bind(code)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::CONFLICT)?;
    let upload_key: Option<Vec<u8>> = approved
        .try_get("upload_public_key")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let device_name: String = approved
        .try_get("device_name")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    sqlx::query(
        "INSERT INTO api_keys (user_id, token_hash, upload_public_key, token_ciphertext, token_nonce, device_name, last_used_at) VALUES ($1, $2, $3, $4, $5, $6, now())",
    )
    .bind(user_id)
    .bind(token_hash.as_slice())
    .bind(upload_key)
    .bind(token_ciphertext)
    .bind(token_nonce)
    .bind(device_name)
    .execute(&mut *tx)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    tx.commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "status": "approved" })))
}

async fn pairing_status(
    State(state): State<AppState>,
    Json(body): Json<PairingStatusBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let code = body.device_code.trim();
    if code.len() != 36
        || !code
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    // Serialize polls and acknowledgements so only the approved handoff can be consumed.
    let mut transaction = state
        .db
        .begin()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let row = sqlx::query(
        "SELECT id, pending_token, CASE WHEN status IN ('pending', 'approved') \
         AND expires_at <= now() THEN 'expired' ELSE status END AS status \
         FROM cli_pairings WHERE device_code = $1 FOR UPDATE",
    )
    .bind(code)
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let status: String = row
        .try_get("status")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    if status == "approved" {
        let id: i64 = row
            .try_get("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let token: String = row
            .try_get("pending_token")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let acknowledging = body.received_token_sha256.is_some();
        if let Some(proof) = &body.received_token_sha256 {
            let digest = hex::decode(proof).map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
            let matched: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM cli_pairings WHERE id = $1 AND token_hash = $2)",
            )
            .bind(id)
            .bind(digest)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if !matched {
                return Err(StatusCode::UNAUTHORIZED);
            }
        }
        if acknowledging || !body.retryable_delivery {
            sqlx::query(
                "UPDATE cli_pairings SET consumed_at = now(), status = 'consumed', pending_token = NULL WHERE id = $1",
            ).bind(id).execute(&mut *transaction).await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
        transaction
            .commit()
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        return Ok(Json(if acknowledging {
            serde_json::json!({ "status": "consumed" })
        } else {
            serde_json::json!({ "status": "approved", "token": token, "ack_required": body.retryable_delivery })
        }));
    }
    if status == "expired" {
        sqlx::query("UPDATE cli_pairings SET pending_token = NULL WHERE device_code = $1")
            .bind(code)
            .execute(&mut *transaction)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    transaction
        .commit()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({ "status": status })))
}

fn mask_token(token: &str) -> String {
    let tail: String = token
        .chars()
        .rev()
        .take(10)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    format!("••••••••••{tail}")
}

/// Return only whether a key exists and its final ten characters. Plaintext is
/// never recoverable from the server.
async fn api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query(
        "SELECT k.created_at, (k.upload_public_key IS NOT NULL) AS upload_signing,
                (k.token_ciphertext IS NOT NULL AND k.token_nonce IS NOT NULL) AS recoverable
         FROM api_keys k JOIN users u ON u.id = k.user_id
         WHERE u.auth_subject = $1 AND k.revoked_at IS NULL
         ORDER BY k.created_at DESC LIMIT 1",
    )
    .bind(&sub)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let upload_signing = row
        .as_ref()
        .and_then(|row| row.try_get::<bool, _>("upload_signing").ok())
        .unwrap_or(false);
    let recoverable = row
        .as_ref()
        .and_then(|row| row.try_get::<bool, _>("recoverable").ok())
        .unwrap_or(false);
    Ok(Json(serde_json::json!({
        "has_key": row.is_some(),
        "masked": if row.is_some() { "••••••••••" } else { "" },
        "upload_signing": upload_signing,
        "recoverable": recoverable,
    })))
}

async fn reveal_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if headers.contains_key(axum::http::header::AUTHORIZATION) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query(
        "SELECT k.token_hash, k.token_ciphertext, k.token_nonce FROM api_keys k
         JOIN users u ON u.id = k.user_id
         WHERE u.auth_subject = $1 AND k.revoked_at IS NULL
         ORDER BY k.created_at DESC LIMIT 1",
    )
    .bind(sub)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    let ciphertext: Option<Vec<u8>> = row
        .try_get("token_ciphertext")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let nonce: Option<Vec<u8>> = row
        .try_get("token_nonce")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (Some(ciphertext), Some(nonce)) = (ciphertext, nonce) else {
        return Err(StatusCode::CONFLICT);
    };
    let token_hash: Vec<u8> = row
        .try_get("token_hash")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let token = decrypt_api_token(ciphertext, nonce, token_hash)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(serde_json::json!({"api_key":token})),
    ))
}

/// Create an additional recoverable API key without signing out other devices.
async fn rotate_api_key(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    if headers.contains_key(axum::http::header::AUTHORIZATION) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id: i64 = sqlx::query_scalar("SELECT id FROM users WHERE auth_subject = $1")
        .bind(&sub)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let (token, token_hash) = issue_token();
    let (token_ciphertext, token_nonce) = encrypt_api_token(&token)?;
    sqlx::query("INSERT INTO api_keys (user_id, token_hash, token_ciphertext, token_nonce, device_name, last_used_at) VALUES ($1, $2, $3, $4, 'HackAI API key', now())")
        .bind(user_id)
        .bind(token_hash.as_slice())
        .bind(token_ciphertext)
        .bind(token_nonce)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(serde_json::json!({
            "api_key": token,
            "masked": mask_token(&token),
            "upload_signing": false,
            "message": "Run hackai login to enroll a local upload signing key.",
        })),
    ))
}

/// Profile of the currently authenticated user. Protected by the session cookie;
/// returns 401 when no valid session exists.
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Result<Json<Me>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query(
        "SELECT id, username, display_name, email, slack_id, avatar_url, country_code, \
                 profile_public, leaderboard_opt_out, is_admin, is_ultra_admin, needs_username, \
                 (EXISTS (SELECT 1 FROM ysws_program_reviewers pr WHERE pr.user_id = users.id) OR EXISTS (SELECT 1 FROM ysws_project_reviewers rr JOIN projects p ON p.id = rr.project_id WHERE rr.user_id = users.id AND p.ysws_review_opt_in = TRUE AND p.deleted_at IS NULL)) AS is_program_reviewer \
             FROM users WHERE auth_subject = $1",
    )
    .bind(&sub)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(Me {
        needs_username: row
            .try_get("needs_username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        id: row
            .try_get::<i64, _>("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .to_string(),
        username: row
            .try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        display_name: row.try_get("display_name").ok(),
        email: row.try_get("email").ok(),
        slack_id: row.try_get("slack_id").ok(),
        avatar_url: row.try_get("avatar_url").ok(),
        country_code: row.try_get("country_code").ok(),
        profile_public: row.try_get("profile_public").unwrap_or(true),
        leaderboard_opt_out: row.try_get("leaderboard_opt_out").unwrap_or(false),
        is_admin: row.try_get("is_admin").unwrap_or(false),
        is_ultra_admin: row.try_get("is_ultra_admin").unwrap_or(false),
        is_program_reviewer: row.try_get("is_program_reviewer").unwrap_or(false),
    }))
}

/// Body for POST /api/v1/me/profile. Mirrors what the settings frontend sends.
#[derive(Deserialize)]
pub struct ProfileBody {
    pub username: String,
    pub profile_public: bool,
    pub country_code: Option<String>,
    pub leaderboard_opt_out: bool,
}

/// Username rule mirrored from the frontend: lowercase alphanumerics and single
/// hyphens, 3–30 chars, no leading/trailing/consecutive hyphens.
#[derive(Deserialize)]
struct UsernameClaim {
    username: String,
}

async fn claim_username(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<UsernameClaim>,
) -> Result<StatusCode, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let username = body.username.trim().to_ascii_lowercase();
    if !username_valid(&username) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let result = sqlx::query(
        "UPDATE users SET username = $1, needs_username = FALSE
         WHERE auth_subject = $2 AND needs_username",
    )
    .bind(username)
    .bind(sub)
    .execute(&state.db)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|error| error.is_unique_violation())
        {
            StatusCode::CONFLICT
        } else {
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    if result.rows_affected() == 0 {
        return Err(StatusCode::CONFLICT);
    }
    Ok(StatusCode::NO_CONTENT)
}

fn username_valid(s: &str) -> bool {
    let bytes = s.as_bytes();
    if !(3..=30).contains(&bytes.len()) {
        return false;
    }
    let mut prev_hyphen = false;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'-' {
            if i == 0 || i == bytes.len() - 1 || prev_hyphen {
                return false;
            }
            prev_hyphen = true;
        } else if !matches!(b, b'a'..=b'z' | b'0'..=b'9') {
            return false;
        } else {
            prev_hyphen = false;
        }
    }
    true
}

/// Country code, when present, must be exactly two uppercase ASCII letters
/// (matching the users.country_code CHECK constraint).
fn country_code_valid(cc: &str) -> bool {
    cc.len() == 2 && cc.bytes().all(|byte| byte.is_ascii_uppercase())
}

/// Update the current user's public profile. Returns 409 when the requested
/// username is already taken by another account.
async fn set_profile(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ProfileBody>,
) -> Result<Json<Me>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let username = body.username.trim().to_lowercase();
    if !username_valid(&username) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    if let Some(cc) = body.country_code.as_deref()
        && !cc.is_empty()
        && !country_code_valid(cc)
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let taken: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM users WHERE username = $1 AND id != $2 LIMIT 1")
            .bind(&username)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if taken.is_some() {
        return Err(StatusCode::CONFLICT);
    }

    sqlx::query(
        "UPDATE users SET username = $1, needs_username = FALSE, profile_public = $2, country_code = $3, \
                 leaderboard_opt_out = $4 WHERE id = $5",
    )
    .bind(&username)
    .bind(body.profile_public)
    .bind(body.country_code.as_deref().filter(|cc| !cc.is_empty()))
    .bind(body.leaderboard_opt_out)
    .bind(user_id)
    .execute(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let row = sqlx::query(
        "SELECT id, username, display_name, email, slack_id, avatar_url, country_code, \
                 profile_public, leaderboard_opt_out, is_admin, is_ultra_admin, needs_username, \
                 (EXISTS (SELECT 1 FROM ysws_program_reviewers pr WHERE pr.user_id = users.id) OR EXISTS (SELECT 1 FROM ysws_project_reviewers rr JOIN projects p ON p.id = rr.project_id WHERE rr.user_id = users.id AND p.ysws_review_opt_in = TRUE AND p.deleted_at IS NULL)) AS is_program_reviewer \
             FROM users WHERE id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;

    Ok(Json(Me {
        needs_username: row
            .try_get("needs_username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        id: row
            .try_get::<i64, _>("id")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .to_string(),
        username: row
            .try_get("username")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        display_name: row.try_get("display_name").ok(),
        email: row.try_get("email").ok(),
        slack_id: row.try_get("slack_id").ok(),
        avatar_url: row.try_get("avatar_url").ok(),
        country_code: row.try_get("country_code").ok(),
        profile_public: row.try_get("profile_public").unwrap_or(true),
        leaderboard_opt_out: row.try_get("leaderboard_opt_out").unwrap_or(false),
        is_admin: row.try_get("is_admin").unwrap_or(false),
        is_ultra_admin: row.try_get("is_ultra_admin").unwrap_or(false),
        is_program_reviewer: row.try_get("is_program_reviewer").unwrap_or(false),
    }))
}

/// Check whether a username is available for the current user to claim.
/// Returns { may_be_available: boolean }.
async fn username_availability(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(username): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let username = username.trim().to_lowercase();
    if !username_valid(&username) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }

    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let taken: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM users WHERE username = $1 AND id != $2 LIMIT 1")
            .bind(&username)
            .bind(user_id)
            .fetch_optional(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "may_be_available": taken.is_none(),
    })))
}

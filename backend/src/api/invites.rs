//! Invites: an admin creates a link, the invited person sets their own password.

use crate::api::auth::{hash_password, CurrentUser};
use crate::api::permissions::{require_admin, valid_role};
use crate::api::validate::{non_empty, valid_username, validate_password};
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/api/invite/:token", get(get_invite))
        .route("/api/invite/:token/accept", post(accept_invite))
}

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/invites", post(create_invite))
}

#[derive(Deserialize)]
struct CreateInvite {
    username: String,
    /// admin | member | viewer
    role: Option<String>,
    /// Stored for reference; no mail is sent.
    email: Option<String>,
    /// Default 7
    expires_in_days: Option<u32>,
}

#[derive(Deserialize)]
struct AcceptInvite {
    password: String,
}

fn not_found() -> Error {
    Error::NotFound("Invite not found or expired".into())
}

/// Fails if the name is taken.
pub(super) async fn check_username_free(state: &AppState, username: &str) -> AppResult<()> {
    match state.db.get_user_by_username(username).await? {
        Some(_) => Err(Error::AlreadyExists("Username already exists".into())),
        None => Ok(()),
    }
}

async fn create_invite(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<CreateInvite>,
) -> AppResult<(StatusCode, Json<Value>)> {
    require_admin(&user)?;
    let username = valid_username(&payload.username)?;
    let role = valid_role(payload.role.as_deref())?;
    check_username_free(&state, username).await?;
    let days = payload.expires_in_days.unwrap_or(7).clamp(1, 365);
    let token = Uuid::new_v4().to_string();
    let email = non_empty(payload.email);
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_invite_token(&id, &token, username, role, email.as_deref(), days)
        .await?;
    let expires_at = chrono::Utc::now() + chrono::Duration::days(days.into());
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "invite_link": format!("{}/ui/invite?token={token}", state.config.app_url),
            "token": token,
            "username": username,
            "role": role,
            "expires_at": expires_at.to_rfc3339(),
        })),
    ))
}

async fn get_invite(
    State(state): State<AppState>,
    Path(token): Path<String>,
) -> AppResult<Json<Value>> {
    let invite = state.db.get_invite_by_token(&token).await?;
    let invite = invite.ok_or_else(not_found)?;
    Ok(Json(json!({
        "username": invite.username,
        "role": invite.role,
        "valid": true,
    })))
}

async fn accept_invite(
    State(state): State<AppState>,
    Path(token): Path<String>,
    Json(payload): Json<AcceptInvite>,
) -> AppResult<Json<Value>> {
    let invite = state.db.get_invite_by_token(&token).await?;
    let invite = invite.ok_or_else(not_found)?;
    validate_password(&payload.password)?;
    check_username_free(&state, &invite.username).await?;
    let hash = hash_password(&payload.password).await?;
    let id = Uuid::new_v4().to_string();
    // The unique username keeps two simultaneous requests from both succeeding.
    state
        .db
        .create_user(&id, &invite.username, &hash, &invite.role)
        .await?;
    state.db.mark_invite_used(&invite.id).await?;
    Ok(Json(json!({ "ok": true, "username": invite.username })))
}

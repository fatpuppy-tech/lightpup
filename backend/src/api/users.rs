//! User management (admin only).

use crate::api::auth::{hash_password, CurrentUser};
use crate::api::invites::check_username_free;
use crate::api::permissions::{permission_keys, require_admin, roles, valid_role};
use crate::api::validate::{invalid, valid_username, validate_password};
use crate::db::User;
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/users", get(list_users).post(create_user))
        .route("/api/users/:id", get(get_user).patch(update_user))
        .route(
            "/api/users/:id/permissions",
            get(get_permissions).put(set_permissions),
        )
}

/// A user without credentials. Permissions add to what the role allows.
#[derive(Serialize)]
struct UserInfo {
    id: String,
    username: String,
    role: String,
    created_at: String,
    permissions: Vec<String>,
}

#[derive(Deserialize)]
struct CreateUser {
    username: String,
    password: String,
    /// admin | member | viewer
    role: Option<String>,
}

#[derive(Deserialize)]
struct UpdateUser {
    role: String,
}

#[derive(Serialize, Deserialize)]
struct Permissions {
    permissions: Vec<String>,
}

async fn load(state: &AppState, id: &str) -> AppResult<User> {
    let user = state.db.get_user_by_id(id).await?;
    user.ok_or_else(|| Error::NotFound("User not found".into()))
}

async fn info(state: &AppState, user: User) -> AppResult<UserInfo> {
    Ok(UserInfo {
        permissions: state.db.get_user_permissions(&user.id).await?,
        id: user.id,
        username: user.username,
        role: user.role,
        created_at: user.created_at,
    })
}

async fn list_users(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<UserInfo>>> {
    require_admin(&user)?;
    let mut users = Vec::new();
    for user in state.db.list_users().await? {
        users.push(info(&state, user).await?);
    }
    Ok(Json(users))
}

async fn get_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<UserInfo>> {
    require_admin(&user)?;
    let user = load(&state, &id).await?;
    Ok(Json(info(&state, user).await?))
}

async fn create_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<CreateUser>,
) -> AppResult<(StatusCode, Json<UserInfo>)> {
    require_admin(&user)?;
    let username = valid_username(&payload.username)?;
    validate_password(&payload.password)?;
    let role = valid_role(payload.role.as_deref())?;
    check_username_free(&state, username).await?;
    let hash = hash_password(&payload.password).await?;
    let id = Uuid::new_v4().to_string();
    state.db.create_user(&id, username, &hash, role).await?;
    let user = load(&state, &id).await?;
    Ok((StatusCode::CREATED, Json(info(&state, user).await?)))
}

async fn update_user(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<UpdateUser>,
) -> AppResult<Json<UserInfo>> {
    require_admin(&user)?;
    let role = valid_role(Some(&payload.role))?;
    let target = load(&state, &id).await?;
    if id == user.id {
        return Err(Error::Forbidden(
            "You cannot change your own role. Ask another admin to do it.".into(),
        ));
    }
    if target.role == roles::ADMIN
        && role != roles::ADMIN
        && state.db.count_users_with_role(roles::ADMIN).await? <= 1
    {
        return Err(Error::Forbidden(
            "Cannot remove the last admin. Promote another user to admin first.".into(),
        ));
    }
    state.db.update_user_role(&id, role).await?;
    let user = load(&state, &id).await?;
    Ok(Json(info(&state, user).await?))
}

async fn get_permissions(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Permissions>> {
    require_admin(&user)?;
    load(&state, &id).await?;
    let permissions = state.db.get_user_permissions(&id).await?;
    Ok(Json(Permissions { permissions }))
}

async fn set_permissions(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<Permissions>,
) -> AppResult<Json<Permissions>> {
    require_admin(&user)?;
    load(&state, &id).await?;
    let known = |p: &String| permission_keys::ALL.contains(&p.as_str());
    if let Some(unknown) = payload.permissions.iter().find(|p| !known(p)) {
        return invalid(format!("Unknown permission \"{unknown}\""));
    }
    state
        .db
        .set_user_permissions(&id, &payload.permissions)
        .await?;
    let permissions = state.db.get_user_permissions(&id).await?;
    Ok(Json(Permissions { permissions }))
}

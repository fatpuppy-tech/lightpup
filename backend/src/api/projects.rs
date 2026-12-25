//! Projects: members, shared environment variables, and the older project-level environments.

use crate::api::applications::remove_in_background;
use crate::api::auth::CurrentUser;
use crate::api::permissions::{
    require_create_projects, require_project_edit, require_project_members_edit,
    require_project_view, roles, valid_role, visible_project_ids,
};
use crate::api::validate::{valid_env_key, valid_name, NAME_MAX_LEN};
use crate::db::{EnvVar, Environment, Project, ProjectMember};
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list_projects).post(create_project))
        .route("/api/projects/:id", get(get_project).delete(delete_project))
        .route(
            "/api/projects/:id/environments",
            get(list_environments).post(create_environment),
        )
        .route(
            "/api/projects/:id/members",
            get(list_members).post(add_member),
        )
        .route("/api/projects/:id/members/:user_id", delete(remove_member))
        .route("/api/projects/:id/env", get(list_env).post(set_env))
        .route("/api/projects/:id/env/:key", delete(delete_env))
}

#[derive(Deserialize)]
struct CreateProject {
    name: String,
    description: Option<String>,
}

#[derive(Deserialize)]
struct CreateEnvironment {
    name: String,
    is_production: bool,
}

#[derive(Deserialize)]
struct AddMember {
    user_id: String,
    /// admin | member | viewer, within this project
    role: Option<String>,
}

async fn list_projects(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<Project>>> {
    let mut projects = state.db.get_projects().await?;
    if let Some(visible) = visible_project_ids(&state, &user).await? {
        projects.retain(|p| visible.contains(&p.id));
    }
    Ok(Json(projects))
}

async fn create_project(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<CreateProject>,
) -> AppResult<Json<Project>> {
    require_create_projects(&state, &user).await?;
    let name = valid_name(&payload.name, NAME_MAX_LEN)?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_project(&id, name, payload.description.as_deref())
        .await?;
    // Non-admins only see projects they belong to, so the creator has to join.
    if !user.is_admin() {
        state
            .db
            .add_project_member(&user.id, &id, roles::ADMIN)
            .await?;
    }
    Ok(Json(state.db.get_project(&id).await?))
}

async fn get_project(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Project>> {
    require_project_view(&state, &user, &id).await?;
    Ok(Json(state.db.get_project(&id).await?))
}

async fn delete_project(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    require_project_edit(&state, &user, &id).await?;
    let mut removed = Vec::new();
    for app in state.db.get_applications(&id).await? {
        let previews = state.db.get_previews(&app.id).await?;
        removed.push((app, previews));
    }
    state.db.delete_project(&id).await?;
    remove_in_background(&state, removed);
    Ok(Json(serde_json::json!({ "deleted": true })))
}

async fn list_environments(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<Environment>>> {
    require_project_view(&state, &user, &id).await?;
    Ok(Json(state.db.get_environments(&id).await?))
}

async fn create_environment(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(project_id): Path<String>,
    Json(payload): Json<CreateEnvironment>,
) -> AppResult<Json<Environment>> {
    require_project_edit(&state, &user, &project_id).await?;
    let name = valid_name(&payload.name, NAME_MAX_LEN)?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_environment(&id, &project_id, name, payload.is_production)
        .await?;
    Ok(Json(state.db.get_environment(&id).await?))
}

async fn list_members(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<ProjectMember>>> {
    require_project_view(&state, &user, &id).await?;
    Ok(Json(state.db.list_project_members(&id).await?))
}

async fn add_member(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(project_id): Path<String>,
    Json(payload): Json<AddMember>,
) -> AppResult<(StatusCode, Json<ProjectMember>)> {
    require_project_members_edit(&state, &user, &project_id).await?;
    let role = valid_role(payload.role.as_deref())?;
    let member = state.db.get_user_by_id(&payload.user_id).await?;
    let member = member.ok_or_else(|| Error::NotFound("User not found".into()))?;
    state
        .db
        .add_project_member(&member.id, &project_id, role)
        .await?;
    let member = ProjectMember {
        user_id: member.id,
        username: member.username,
        role: role.to_string(),
    };
    Ok((StatusCode::CREATED, Json(member)))
}

async fn remove_member(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((project_id, user_id)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    require_project_members_edit(&state, &user, &project_id).await?;
    state
        .db
        .remove_project_member(&user_id, &project_id)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<EnvVar>>> {
    require_project_view(&state, &user, &id).await?;
    Ok(Json(state.db.list_project_env(&id).await?))
}

async fn set_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(mut var): Json<EnvVar>,
) -> AppResult<(StatusCode, Json<EnvVar>)> {
    require_project_edit(&state, &user, &id).await?;
    var.key = valid_env_key(&var.key)?.to_string();
    state.db.set_project_env(&id, &var.key, &var.value).await?;
    Ok((StatusCode::CREATED, Json(var)))
}

async fn delete_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, key)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    require_project_edit(&state, &user, &id).await?;
    state.db.delete_project_env(&id, &key).await?;
    Ok(StatusCode::NO_CONTENT)
}

//! Applications: settings, environment variables, and what is running.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{
    deployable_app, editable_app, require_project_edit, require_project_view, viewable_app,
    visible_project_ids,
};
use crate::api::types::{ApplicationPatch, CreateApplicationRequest};
use crate::api::validate::{
    invalid, non_empty, valid_domain, valid_env_key, valid_name, NAME_MAX_LEN,
};
use crate::db::{Application, EnvVar, PreviewEnvironment};
use crate::deploy::{self, database};
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/:id/applications",
            get(list_applications).post(create_application),
        )
        .route("/api/applications", get(list_recent_applications))
        .route(
            "/api/applications/:id",
            get(get_application)
                .put(update_application)
                .patch(update_application)
                .delete(delete_application),
        )
        .route("/api/applications/:id/start", post(start_application))
        .route("/api/applications/:id/stop", post(stop_application))
        .route("/api/applications/:id/logs", get(application_logs))
        .route("/api/applications/:id/env", get(list_env).post(set_env))
        .route("/api/applications/:id/env/:key", delete(delete_env))
}

async fn list_applications(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(project_id): Path<String>,
) -> AppResult<Json<Vec<Application>>> {
    require_project_view(&state, &user, &project_id).await?;
    Ok(Json(state.db.get_applications(&project_id).await?))
}

async fn list_recent_applications(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<Application>>> {
    let visible = visible_project_ids(&state, &user).await?;
    let apps = state.db.get_recent_applications(visible.as_deref(), 12);
    Ok(Json(apps.await?))
}

async fn get_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Application>> {
    Ok(Json(viewable_app(&state, &user, &id).await?))
}

async fn create_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(project_id): Path<String>,
    Json(payload): Json<CreateApplicationRequest>,
) -> AppResult<Json<Application>> {
    require_project_edit(&state, &user, &project_id).await?;
    let mut app = Application {
        id: Uuid::new_v4().to_string(),
        project_id,
        build_type: "static".into(),
        port: 80,
        ..Default::default()
    };
    let host_access = payload.settings.compose_host_access;
    apply(&mut app, payload.settings)?;
    set_host_access(&user, None, &mut app, host_access)?;
    validate(&state, &app).await?;

    // The user's own variables may refer to the connection settings: `${DB_HOST}`.
    let mut env = std::collections::BTreeMap::new();
    if let Some(kind) = non_empty(payload.db_preset_id) {
        let name = non_empty(payload.db_name).unwrap_or_else(|| app.name.clone());
        env = database::connection_env(&kind, &app.id, &name)?;
        app.database_kind = Some(kind);
    }
    let database_env = env.clone();
    for (key, mut value) in payload.env {
        for (name, replacement) in &database_env {
            value = value.replace(&format!("${{{name}}}"), replacement);
        }
        env.insert(valid_env_key(&key)?.to_string(), value);
    }

    [app.port_primary, app.port_staging] = deploy::allocate_ports(&state).await?;
    state.db.create_application(&app).await?;
    for (key, value) in env {
        state.db.set_application_env(&app.id, &key, &value).await?;
    }
    Ok(Json(state.db.get_application(&app.id).await?))
}

async fn update_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(patch): Json<ApplicationPatch>,
) -> AppResult<Json<Application>> {
    let before = editable_app(&state, &user, &id).await?;
    let mut app = before.clone();
    let host_access = patch.compose_host_access;
    apply(&mut app, patch)?;
    set_host_access(&user, Some(&before), &mut app, host_access)?;
    validate(&state, &app).await?;
    state.db.update_application(&app).await?;
    Ok(Json(state.db.get_application(&id).await?))
}

/// Copy the fields present in the request. For optional settings, null or "" clears them.
fn apply(app: &mut Application, patch: ApplicationPatch) -> AppResult<()> {
    if let Some(name) = patch.name {
        app.name = valid_name(&name, NAME_MAX_LEN)?.to_string();
    }
    if let Some(image) = patch.image {
        app.image = image.trim().to_string();
    }
    if let Some(port) = patch.port {
        app.port = port;
    }
    if let Some(build_type) = patch.build_type {
        app.build_type = build_type;
    }
    if let Some(domain) = patch.domain {
        app.domain = non_empty(domain).map(|d| valid_domain(&d)).transpose()?;
    }
    if let Some(volumes) = patch.volumes {
        app.volumes = non_empty(volumes);
        deploy::parse_volumes(app.volumes.as_deref().unwrap_or_default())?;
    }
    if let Some(enabled) = patch.preview_pull_requests {
        app.preview_pull_requests = enabled;
    }
    if let Some(timeout) = patch.health_timeout_secs {
        app.health_timeout_secs = timeout;
    }
    for (target, value) in [
        (&mut app.repo_url, patch.repo_url),
        (&mut app.repo_branch, patch.repo_branch),
        (&mut app.dockerfile_path, patch.dockerfile_path),
        (&mut app.dockerfile_content, patch.dockerfile_content),
        (
            &mut app.docker_compose_content,
            patch.docker_compose_content,
        ),
        (&mut app.node_id, patch.server_id),
        (&mut app.health_path, patch.health_path),
    ] {
        if let Some(value) = value {
            *target = non_empty(value);
        }
    }
    Ok(())
}

/// Host access is an admin's approval of one particular Compose file. Others can keep or drop it,
/// but not grant it, and it ends when they change the file.
fn set_host_access(
    user: &CurrentUser,
    before: Option<&Application>,
    app: &mut Application,
    requested: Option<bool>,
) -> AppResult<()> {
    let granted = before.is_some_and(|b| b.compose_host_access);
    if user.is_admin() {
        app.compose_host_access = requested.unwrap_or(granted);
        return Ok(());
    }
    if requested == Some(true) && !granted {
        return Err(Error::Forbidden(
            "Only an admin can allow access to the server".into(),
        ));
    }
    let same_file = before.is_some_and(|b| b.docker_compose_content == app.docker_compose_content);
    app.compose_host_access = granted && same_file && requested != Some(false);
    Ok(())
}

async fn validate(state: &AppState, app: &Application) -> AppResult<()> {
    if app.name.is_empty() {
        return invalid("Name is required");
    }
    if app.image.is_empty() || app.image.contains(char::is_whitespace) || app.image.starts_with('-')
    {
        return invalid("Image must be a Docker image name");
    }
    if app.port == 0 {
        return invalid("Port must be between 1 and 65535");
    }
    if !["static", "docker", "docker_compose", "railpack"].contains(&app.build_type.as_str()) {
        return invalid("build_type must be static, docker, docker_compose or railpack");
    }
    if app.is_compose() && app.docker_compose_content.is_none() {
        return invalid("Compose file is required");
    }
    if let Some(server) = &app.node_id {
        state.db.get_node(server).await?;
    }
    if let Some(domain) = &app.domain {
        let owner = state.db.get_application_by_domain(domain).await?;
        if owner.is_some_and(|other| other.id != app.id) {
            return Err(Error::AlreadyExists(format!(
                "The domain {domain} is already used by another application"
            )));
        }
    }
    Ok(())
}

async fn delete_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let app = editable_app(&state, &user, &id).await?;
    let previews = state.db.get_previews(&app.id).await?;
    state.db.delete_application(&app.id).await?;
    tokio::spawn(async move { remove_all(&state, vec![(app, previews)]).await });
    Ok(Json(serde_json::json!({ "deleted": true })))
}

/// Remove what deleted applications were running. Run it in the background: it can wait for a
/// running deployment, or for a remote server.
pub(super) async fn remove_all(
    state: &AppState,
    apps: Vec<(Application, Vec<PreviewEnvironment>)>,
) {
    for (app, previews) in apps {
        deploy::remove(state, &app, &previews).await;
    }
}

async fn start_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Application>> {
    let app = deployable_app(&state, &user, &id).await?;
    deploy::set_running(&state, &app, true).await?;
    Ok(Json(state.db.get_application(&id).await?))
}

async fn stop_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Application>> {
    let app = deployable_app(&state, &user, &id).await?;
    deploy::set_running(&state, &app, false).await?;
    Ok(Json(state.db.get_application(&id).await?))
}

#[derive(Deserialize)]
struct LogsQuery {
    tail: Option<usize>,
}

async fn application_logs(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Query(query): Query<LogsQuery>,
) -> AppResult<Json<serde_json::Value>> {
    let app = viewable_app(&state, &user, &id).await?;
    let tail = query.tail.unwrap_or(200).min(5000);
    let logs = deploy::logs(&state, &app, tail).await?;
    Ok(Json(serde_json::json!({ "logs": logs })))
}

async fn list_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Vec<EnvVar>>> {
    viewable_app(&state, &user, &id).await?;
    Ok(Json(state.db.list_application_env(&id).await?))
}

async fn set_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(mut var): Json<EnvVar>,
) -> AppResult<(StatusCode, Json<EnvVar>)> {
    editable_app(&state, &user, &id).await?;
    var.key = valid_env_key(&var.key)?.to_string();
    state
        .db
        .set_application_env(&id, &var.key, &var.value)
        .await?;
    Ok((StatusCode::CREATED, Json(var)))
}

async fn delete_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, key)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    editable_app(&state, &user, &id).await?;
    state.db.delete_application_env(&id, &key).await?;
    Ok(StatusCode::NO_CONTENT)
}

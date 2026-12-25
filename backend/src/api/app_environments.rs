//! Named sets of variables per application. The default one is applied on deploy.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{editable_app, viewable_app};
use crate::api::validate::{invalid, valid_env_key, valid_name};
use crate::db::{parse_env_json, ApplicationEnvironment};
use crate::{AppResult, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/environments", get(list).post(create))
        .route(
            "/api/applications/:id/environments/:env_id",
            get(get_one).put(update).delete(remove),
        )
        .route(
            "/api/applications/:id/environments/:env_id/set-default",
            post(set_default),
        )
}

#[derive(Deserialize)]
struct EnvironmentRequest {
    name: Option<String>,
    /// JSON object as a string: `{"KEY": "value"}`
    env_vars: Option<String>,
}

fn check_vars(json: &str) -> AppResult<()> {
    for key in parse_env_json(json)?.keys() {
        valid_env_key(key)?;
    }
    Ok(())
}

async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
) -> AppResult<Json<Vec<ApplicationEnvironment>>> {
    viewable_app(&state, &user, &app_id).await?;
    Ok(Json(state.db.list_app_environments(&app_id).await?))
}

async fn get_one(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> AppResult<Json<ApplicationEnvironment>> {
    viewable_app(&state, &user, &app_id).await?;
    Ok(Json(state.db.get_app_environment(&app_id, &env_id).await?))
}

async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<EnvironmentRequest>,
) -> AppResult<(StatusCode, Json<ApplicationEnvironment>)> {
    editable_app(&state, &user, &app_id).await?;
    let name = valid_name(payload.name.as_deref().unwrap_or_default(), 64)?;
    let vars = payload.env_vars.unwrap_or_else(|| "{}".into());
    check_vars(&vars)?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_app_environment(&id, &app_id, name, &vars, false)
        .await?;
    let env = state.db.get_app_environment(&app_id, &id).await?;
    Ok((StatusCode::CREATED, Json(env)))
}

async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
    Json(payload): Json<EnvironmentRequest>,
) -> AppResult<Json<ApplicationEnvironment>> {
    editable_app(&state, &user, &app_id).await?;
    let env = state.db.get_app_environment(&app_id, &env_id).await?;
    let name = payload.name.unwrap_or(env.name);
    let name = valid_name(&name, 64)?;
    let vars = payload.env_vars.unwrap_or(env.env_vars);
    check_vars(&vars)?;
    state
        .db
        .update_app_environment(&env_id, name, &vars)
        .await?;
    Ok(Json(state.db.get_app_environment(&app_id, &env_id).await?))
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    editable_app(&state, &user, &app_id).await?;
    let env = state.db.get_app_environment(&app_id, &env_id).await?;
    if env.is_default {
        return invalid("Cannot delete the default environment. Make another one default first.");
    }
    state.db.delete_app_environment(&env_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn set_default(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, env_id)): Path<(String, String)>,
) -> AppResult<Json<ApplicationEnvironment>> {
    editable_app(&state, &user, &app_id).await?;
    state.db.get_app_environment(&app_id, &env_id).await?;
    state
        .db
        .set_default_app_environment(&app_id, &env_id)
        .await?;
    Ok(Json(state.db.get_app_environment(&app_id, &env_id).await?))
}

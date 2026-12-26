//! Previews: a branch, built and running under its own host name.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{deployable_app, editable_app, viewable_app};
use crate::api::validate::valid_env_key;
use crate::db::{EnvVar, PreviewEnvironment};
use crate::deploy::preview;
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/previews", get(list).post(create))
        .route("/api/applications/:id/previews/:preview_id", delete(remove))
        .route(
            "/api/applications/:id/previews/:preview_id/rebuild",
            post(rebuild),
        )
        .route(
            "/api/applications/:id/preview-env",
            get(list_env).post(set_env),
        )
        .route("/api/applications/:id/preview-env/:key", delete(delete_env))
}

#[derive(Deserialize)]
struct CreateRequest {
    branch: String,
    /// Absent: stays until it is deleted.
    expires_in_days: Option<i64>,
}

async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
) -> AppResult<Json<Vec<PreviewEnvironment>>> {
    viewable_app(&state, &user, &app_id).await?;
    Ok(Json(state.db.get_previews(&app_id).await?))
}

async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<CreateRequest>,
) -> AppResult<Json<PreviewEnvironment>> {
    let app = deployable_app(&state, &user, &app_id).await?;
    let preview = preview::start(&state, &app, &payload.branch, payload.expires_in_days);
    Ok(Json(preview.await?))
}

/// The preview, if it belongs to the application and the user may deploy that.
async fn deployable_preview(
    state: &AppState,
    user: &CurrentUser,
    app_id: &str,
    preview_id: &str,
) -> AppResult<PreviewEnvironment> {
    deployable_app(state, user, app_id).await?;
    let preview = state.db.get_preview(preview_id).await?;
    if preview.application_id != app_id {
        return Err(Error::NotFound("Preview not found".into()));
    }
    Ok(preview)
}

async fn rebuild(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, preview_id)): Path<(String, String)>,
) -> AppResult<Json<PreviewEnvironment>> {
    let preview = deployable_preview(&state, &user, &app_id, &preview_id).await?;
    Ok(Json(preview::rebuild(&state, &preview.id).await?))
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, preview_id)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    let preview = deployable_preview(&state, &user, &app_id, &preview_id).await?;
    preview::remove(&state, preview).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
) -> AppResult<Json<Vec<EnvVar>>> {
    viewable_app(&state, &user, &app_id).await?;
    Ok(Json(state.db.list_preview_env(&app_id).await?))
}

async fn set_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(mut var): Json<EnvVar>,
) -> AppResult<(StatusCode, Json<EnvVar>)> {
    editable_app(&state, &user, &app_id).await?;
    var.key = valid_env_key(&var.key)?.to_string();
    state
        .db
        .set_preview_env(&app_id, &var.key, &var.value)
        .await?;
    Ok((StatusCode::CREATED, Json(var)))
}

async fn delete_env(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, key)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    editable_app(&state, &user, &app_id).await?;
    state.db.delete_preview_env(&app_id, &key).await?;
    Ok(StatusCode::NO_CONTENT)
}

//! Preview environments: a branch, built and running under its own host name.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{deployable_app, viewable_app};
use crate::db::PreviewEnvironment;
use crate::deploy::preview;
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/previews", get(list).post(create))
        .route("/api/applications/:id/previews/:preview_id", delete(remove))
        .route("/api/previews/:id/cleanup", post(cleanup))
}

#[derive(Deserialize)]
struct CreateRequest {
    branch: String,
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
    let preview = preview::start(&state, app, &payload.branch, payload.expires_in_days);
    Ok(Json(preview.await?))
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((app_id, preview_id)): Path<(String, String)>,
) -> AppResult<Json<serde_json::Value>> {
    deployable_app(&state, &user, &app_id).await?;
    let preview = state.db.get_preview(&preview_id).await?;
    if preview.application_id != app_id {
        return Err(Error::NotFound("Preview not found".into()));
    }
    preview::remove(&state, &preview).await?;
    Ok(Json(serde_json::json!({ "deleted": true })))
}

async fn cleanup(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<serde_json::Value>> {
    let preview = state.db.get_preview(&id).await?;
    deployable_app(&state, &user, &preview.application_id).await?;
    preview::remove(&state, &preview).await?;
    Ok(Json(serde_json::json!({ "cleaned": true })))
}

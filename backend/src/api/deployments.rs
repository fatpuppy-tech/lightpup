//! Deployments: trigger, release an earlier one, list.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{deployable_app, viewable_app, visible_project_ids};
use crate::api::validate::invalid;
use crate::db::{Deployment, RecentDeployment};
use crate::{deploy, AppResult, AppState};
use axum::{
    extract::{Path, Query, State},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/deploy", post(deploy_application))
        .route("/api/applications/:id/release", post(release))
        .route("/api/applications/:id/deployments", get(list))
        .route("/api/deployments/recent", get(list_recent))
        .route("/api/deployments/:id", get(get_one))
}

#[derive(Deserialize)]
struct DeployRequest {
    #[serde(default)]
    version: String,
}

#[derive(Deserialize)]
struct ReleaseRequest {
    deployment_id: String,
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<u32>,
    offset: Option<u32>,
}

async fn deploy_application(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<DeployRequest>,
) -> AppResult<Json<Deployment>> {
    let app = deployable_app(&state, &user, &app_id).await?;
    Ok(Json(deploy::start(&state, app, payload.version).await?))
}

async fn release(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<ReleaseRequest>,
) -> AppResult<Json<serde_json::Value>> {
    let app = deployable_app(&state, &user, &app_id).await?;
    let deployment = state.db.get_deployment(&payload.deployment_id).await?;
    if deployment.application_id != app_id {
        return invalid("Deployment does not belong to this application");
    }
    let logs = deploy::release(&state, &app, &deployment).await?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "message": "Release completed",
        "logs": logs
    })))
}

async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Query(query): Query<ListQuery>,
) -> AppResult<Json<Vec<Deployment>>> {
    viewable_app(&state, &user, &app_id).await?;
    let limit = query.limit.unwrap_or(20);
    let offset = query.offset.unwrap_or(0);
    let deployments = state
        .db
        .get_deployments_paginated(&app_id, limit, offset)
        .await?;
    Ok(Json(deployments))
}

async fn list_recent(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<RecentDeployment>>> {
    let visible = visible_project_ids(&state, &user).await?;
    let deployments = state.db.get_recent_deployments(visible.as_deref(), 20);
    Ok(Json(deployments.await?))
}

async fn get_one(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Deployment>> {
    let deployment = state.db.get_deployment(&id).await?;
    viewable_app(&state, &user, &deployment.application_id).await?;
    Ok(Json(deployment))
}

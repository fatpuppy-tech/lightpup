//! Deployments list and get API.

use crate::api::auth::CurrentUser;
use crate::api::error::error_response;
use crate::api::permissions::{require_can_view_application, visible_project_ids};
use crate::api::types::DashboardDeployment;
use crate::AppState;
use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde::Deserialize;

const DEFAULT_LIMIT: u32 = 20;
const MAX_LIMIT: u32 = 100;

#[derive(Debug, Deserialize)]
struct ListDeploymentsQuery {
    limit: Option<u32>,
    offset: Option<u32>,
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/deployments", get(list_deployments))
        .route("/api/deployments/recent", get(list_recent_deployments))
        .route("/api/deployments/:id", get(get_deployment))
}

async fn list_deployments(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path(app_id): Path<String>,
    Query(q): Query<ListDeploymentsQuery>,
) -> Response {
    if let Err(resp) = require_can_view_application(&state, &current_user, &app_id).await {
        return resp;
    }
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT);
    let offset = q.offset.unwrap_or(0);
    match state
        .db
        .get_deployments_paginated(&app_id, limit, offset)
        .await
    {
        Ok(deploys) => Json(deploys).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

async fn list_recent_deployments(
    State(state): State<AppState>,
    current_user: CurrentUser,
) -> Response {
    let visible = visible_project_ids(&state, &current_user.id, &current_user.role).await;
    match state
        .db
        .get_recent_deployments_with_app(visible.as_deref(), 20)
        .await
    {
        Ok(pairs) => {
            let deploys: Vec<DashboardDeployment> =
                pairs.into_iter().map(DashboardDeployment::from).collect();
            Json(deploys).into_response()
        }
        Err(e) => error_response(&e).into_response(),
    }
}

async fn get_deployment(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path(id): Path<String>,
) -> Response {
    match state.db.get_deployment(&id).await {
        Ok(deploy) => {
            match require_can_view_application(&state, &current_user, &deploy.application_id).await
            {
                Ok(()) => Json(deploy).into_response(),
                Err(resp) => resp,
            }
        }
        Err(e) => error_response(&e).into_response(),
    }
}

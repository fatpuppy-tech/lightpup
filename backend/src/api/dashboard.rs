//! Overviews: the dashboard, proxied applications, and the instance itself.

use crate::api::auth::CurrentUser;
use crate::api::permissions::visible_project_ids;
use crate::db::{DashboardCounts, ProxyApp, RecentDeployment};
use crate::{AppResult, AppState};
use axum::{extract::State, routing::get, Json, Router};
use serde::Serialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/dashboard", get(dashboard))
        .route("/api/proxy/apps", get(proxy_apps))
        .route("/api/instance", get(instance))
        .route("/api/onboarding", get(onboarding))
}

#[derive(Serialize)]
struct Dashboard {
    #[serde(flatten)]
    counts: DashboardCounts,
    recent_deployments: Vec<RecentDeployment>,
}

async fn dashboard(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Dashboard>> {
    let visible = visible_project_ids(&state, &user).await?;
    let visible = visible.as_deref();
    Ok(Json(Dashboard {
        counts: state.db.get_dashboard_counts(visible).await?,
        recent_deployments: state.db.get_recent_deployments(visible, 10).await?,
    }))
}

async fn proxy_apps(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<Vec<ProxyApp>>> {
    let visible = visible_project_ids(&state, &user).await?;
    Ok(Json(state.db.get_proxy_apps(visible.as_deref()).await?))
}

async fn instance(State(state): State<AppState>) -> Json<Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "docker_available": state.docker.is_some(),
        "data_dir": state.config.data_dir.display().to_string(),
    }))
}

async fn onboarding(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let server_count = state.db.get_nodes().await?.len();
    let project_count = state.db.get_projects().await?.len();
    Ok(Json(json!({
        "needs_onboarding": server_count == 0 && project_count == 0,
        "server_count": server_count,
        "project_count": project_count,
    })))
}

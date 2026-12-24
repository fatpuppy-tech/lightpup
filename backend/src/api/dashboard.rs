//! Dashboard summary API.

use crate::api::auth::CurrentUser;
use crate::api::error::error_response;
use crate::api::permissions::visible_project_ids;
use crate::api::types::{DashboardDeployment, DashboardResponse};
use crate::AppState;
use axum::{
    extract::State,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/dashboard", get(dashboard))
}

async fn dashboard(State(state): State<AppState>, user: CurrentUser) -> Response {
    let visible = visible_project_ids(&state, &user.id, &user.role).await;
    let result = async {
        Ok::<_, crate::Error>(DashboardResponse {
            counts: state.db.get_dashboard_counts(visible.as_deref()).await?,
            recent_deployments: state
                .db
                .get_recent_deployments_with_app(visible.as_deref(), 10)
                .await?
                .into_iter()
                .map(DashboardDeployment::from)
                .collect(),
        })
    }
    .await;
    match result {
        Ok(summary) => Json(summary).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

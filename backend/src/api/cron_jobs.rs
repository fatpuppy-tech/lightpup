//! Scheduled deployments of an application.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{editable_app, viewable_app};
use crate::api::validate::{valid_name, NAME_MAX_LEN};
use crate::db::ScheduledJob;
use crate::{cron, AppResult, AppState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    routing::get,
    Json, Router,
};
use serde::Deserialize;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/cron-jobs", get(list).post(create))
        .route(
            "/api/cron-jobs/:id",
            get(get_one).patch(update).delete(remove),
        )
}

#[derive(Deserialize)]
struct CreateRequest {
    name: String,
    /// Five fields, UTC: minute hour day month weekday.
    cron_expression: String,
}

#[derive(Deserialize)]
struct UpdateRequest {
    name: Option<String>,
    cron_expression: Option<String>,
    enabled: Option<bool>,
}

async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
) -> AppResult<Json<Vec<ScheduledJob>>> {
    viewable_app(&state, &user, &app_id).await?;
    let jobs = state.db.get_scheduled_jobs_by_application(&app_id).await?;
    Ok(Json(jobs))
}

async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(app_id): Path<String>,
    Json(payload): Json<CreateRequest>,
) -> AppResult<Json<ScheduledJob>> {
    editable_app(&state, &user, &app_id).await?;
    let name = valid_name(&payload.name, NAME_MAX_LEN)?;
    cron::parse(&payload.cron_expression)?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_scheduled_job(&id, &app_id, name, payload.cron_expression.trim())
        .await?;
    Ok(Json(state.db.get_scheduled_job(&id).await?))
}

async fn get_one(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<ScheduledJob>> {
    let job = state.db.get_scheduled_job(&id).await?;
    viewable_app(&state, &user, &job.application_id).await?;
    Ok(Json(job))
}

async fn update(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<UpdateRequest>,
) -> AppResult<Json<ScheduledJob>> {
    let job = state.db.get_scheduled_job(&id).await?;
    editable_app(&state, &user, &job.application_id).await?;
    let name = payload
        .name
        .as_deref()
        .map(|n| valid_name(n, NAME_MAX_LEN))
        .transpose()?;
    let expression = payload.cron_expression.as_deref().map(str::trim);
    if let Some(expression) = expression {
        cron::parse(expression)?;
    }
    state
        .db
        .update_scheduled_job(&id, name, expression, payload.enabled)
        .await?;
    Ok(Json(state.db.get_scheduled_job(&id).await?))
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<StatusCode> {
    let job = state.db.get_scheduled_job(&id).await?;
    editable_app(&state, &user, &job.application_id).await?;
    state.db.delete_scheduled_job(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

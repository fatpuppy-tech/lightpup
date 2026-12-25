//! Backups of an application's data. Files contain everything the application stores, so only
//! people who can change the application may download them.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{editable_app, viewable_app};
use crate::api::validate::{invalid, non_empty};
use crate::backup::{self, kinds, BackupFile};
use crate::db::{Application, Backup};
use crate::{cron, AppResult, AppState, Error};
use axum::{
    body::Body,
    extract::{Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tower_http::services::ServeFile;

const MAX_KEEP: u32 = 365;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/applications/:id/backups", get(list).post(create))
        .route("/api/applications/:id/backups/settings", put(settings))
        .route("/api/applications/:id/backups/:backup_id", delete(remove))
        .route(
            "/api/applications/:id/backups/:backup_id/restore",
            post(restore),
        )
        .route(
            "/api/applications/:id/backups/:backup_id/files/:name",
            get(download),
        )
}

#[derive(Serialize)]
struct BackupInfo {
    #[serde(flatten)]
    backup: Backup,
    files: Vec<BackupFile>,
}

#[derive(Serialize)]
struct Overview {
    /// Five-field cron expression in UTC; null when automatic backups are off.
    schedule: Option<String>,
    /// How many automatic backups are kept.
    keep: u32,
    /// Why backups are not possible now, if so.
    problem: Option<String>,
    backups: Vec<BackupInfo>,
}

async fn overview(state: &AppState, app: Application) -> AppResult<Json<Overview>> {
    let backups = state.db.get_backups(&app.id).await?;
    Ok(Json(Overview {
        problem: backup::problem(state, &app).await,
        schedule: app.backup_schedule,
        keep: app.backup_keep,
        backups: backups
            .into_iter()
            .map(|backup| BackupInfo {
                files: match backup.status.as_str() {
                    "success" => backup::files(state, &backup),
                    _ => Vec::new(),
                },
                backup,
            })
            .collect(),
    }))
}

async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Overview>> {
    let app = viewable_app(&state, &user, &id).await?;
    overview(&state, app).await
}

async fn create(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Overview>> {
    let app = editable_app(&state, &user, &id).await?;
    backup::start(&state, &app, kinds::MANUAL).await?;
    overview(&state, app).await
}

#[derive(Deserialize)]
struct Settings {
    schedule: Option<String>,
    keep: u32,
}

async fn settings(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<Settings>,
) -> AppResult<Json<Overview>> {
    editable_app(&state, &user, &id).await?;
    let schedule = non_empty(payload.schedule);
    if let Some(schedule) = &schedule {
        cron::parse(schedule)?;
    }
    if !(1..=MAX_KEEP).contains(&payload.keep) {
        return invalid(format!("Keep between 1 and {MAX_KEEP} backups"));
    }
    state
        .db
        .set_backup_settings(&id, schedule.as_deref(), payload.keep)
        .await?;
    let app = state.db.get_application(&id).await?;
    overview(&state, app).await
}

/// The backup, if it belongs to this application and the user may change the application.
async fn editable_backup(
    state: &AppState,
    user: &CurrentUser,
    app_id: &str,
    backup_id: &str,
) -> AppResult<(Application, Backup)> {
    let app = editable_app(state, user, app_id).await?;
    let backup = state.db.get_backup(backup_id).await?;
    if backup.application_id != app.id {
        return Err(Error::NotFound(format!("Backup {backup_id} not found")));
    }
    Ok((app, backup))
}

async fn restore(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, backup_id)): Path<(String, String)>,
) -> AppResult<Json<Overview>> {
    let (app, backup) = editable_backup(&state, &user, &id, &backup_id).await?;
    backup::start_restore(&state, &app, &backup).await?;
    overview(&state, app).await
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, backup_id)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    let (_, backup) = editable_backup(&state, &user, &id, &backup_id).await?;
    backup::delete(&state, &backup).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn download(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, backup_id, name)): Path<(String, String, String)>,
    req: Request,
) -> AppResult<Response> {
    let (_, backup) = editable_backup(&state, &user, &id, &backup_id).await?;
    let path = backup::file_path(&state, &backup, &name)?;
    let response = ServeFile::new(path).try_call(req).await?;
    let mut response = response.map(Body::new).into_response();
    // Names consist of letters, digits, dots, dashes and underscores.
    let disposition = format!("attachment; filename=\"{name}\"");
    if let Ok(value) = HeaderValue::try_from(disposition) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

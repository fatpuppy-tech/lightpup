//! Backups of an application's data. Files contain everything the application stores, so only
//! people who can change the application may download them.

use crate::api::auth::CurrentUser;
use crate::api::permissions::{editable_app, require_admin, viewable_app};
use crate::api::validate::{invalid, non_empty};
use crate::backup::storage::{Storage, StorageConfig};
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
            "/api/applications/:id/backups/:backup_id/upload",
            post(upload),
        )
        .route(
            "/api/settings/backup-storage",
            get(get_storage).put(set_storage).delete(remove_storage),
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
    /// Whether backups are also copied to S3-compatible storage.
    storage: bool,
    backups: Vec<BackupInfo>,
}

async fn overview(state: &AppState, app: Application) -> AppResult<Json<Overview>> {
    let backups = state.db.get_backups(&app.id).await?;
    Ok(Json(Overview {
        problem: backup::problem(state, &app).await,
        storage: StorageConfig::load(&state.db).await?.is_some(),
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

async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((id, backup_id)): Path<(String, String)>,
) -> AppResult<StatusCode> {
    let (_, backup) = editable_backup(&state, &user, &id, &backup_id).await?;
    backup::start_upload(&state, &backup).await?;
    Ok(StatusCode::NO_CONTENT)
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

// ---- Storage settings ----

/// What the dashboard may see: never the secret key.
#[derive(Serialize)]
struct StorageInfo {
    configured: bool,
    endpoint: String,
    region: String,
    bucket: String,
    prefix: String,
    access_key: String,
}

async fn storage_info(state: &AppState) -> AppResult<Json<StorageInfo>> {
    let config = StorageConfig::load(&state.db).await?;
    let configured = config.is_some();
    let config = config.unwrap_or(StorageConfig {
        endpoint: String::new(),
        region: String::new(),
        bucket: String::new(),
        prefix: String::new(),
        access_key: String::new(),
        secret_key: String::new(),
    });
    Ok(Json(StorageInfo {
        configured,
        endpoint: config.endpoint,
        region: config.region,
        bucket: config.bucket,
        prefix: config.prefix,
        access_key: config.access_key,
    }))
}

async fn get_storage(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<StorageInfo>> {
    require_admin(&user)?;
    storage_info(&state).await
}

#[derive(Deserialize)]
struct StorageRequest {
    endpoint: String,
    region: Option<String>,
    bucket: String,
    prefix: Option<String>,
    access_key: String,
    /// Left out: keep the saved one.
    secret_key: Option<String>,
}

/// Save the storage after checking that it works.
async fn set_storage(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<StorageRequest>,
) -> AppResult<Json<StorageInfo>> {
    require_admin(&user)?;
    let secret_key = match non_empty(payload.secret_key) {
        Some(key) => key,
        None => match StorageConfig::load(&state.db).await? {
            Some(saved) => saved.secret_key,
            None => return invalid("Enter the secret key"),
        },
    };
    let config = StorageConfig {
        endpoint: payload.endpoint.trim().to_string(),
        region: non_empty(payload.region).unwrap_or_else(|| "us-east-1".into()),
        bucket: payload.bucket.trim().to_string(),
        prefix: payload.prefix.unwrap_or_default().trim().to_string(),
        access_key: payload.access_key.trim().to_string(),
        secret_key,
    };
    if config.bucket.is_empty() || config.access_key.is_empty() {
        return invalid("Enter the bucket and the access key");
    }
    let test = Storage::new(&config)?.test().await;
    test.map_err(|e| Error::InvalidInput(e.to_string()))?;
    config.save(&state.db).await?;
    let copy = state.clone();
    tokio::spawn(async move {
        if let Err(e) = backup::upload_own_database(&copy).await {
            tracing::warn!("Uploading LightPup's database: {e}");
        }
    });
    storage_info(&state).await
}

/// Stop copying backups. What is in the storage stays there.
async fn remove_storage(
    State(state): State<AppState>,
    user: CurrentUser,
) -> AppResult<Json<StorageInfo>> {
    require_admin(&user)?;
    StorageConfig::clear(&state.db).await?;
    storage_info(&state).await
}

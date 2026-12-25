//! Backups of an application's data: its managed database and its volumes.
//!
//! A backup is a directory `<backup dir>/<application id>/<backup id>` with `database.sql.gz` and
//! one `<volume>.tar.gz` per volume, which can also be restored by hand.

mod files;
pub mod storage;

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::db::{Application, Backup};
use crate::deploy::{self, database};
use crate::docker::ContainerState;
use crate::{cron, AppResult, AppState, Error};
use storage::{Storage, StorageConfig};

const DATABASE_FILE: &str = "database.sql.gz";
const VOLUME_SUFFIX: &str = ".tar.gz";
/// Copies of LightPup's own database, one per day.
const KEEP_OWN: usize = 7;

pub mod kinds {
    pub const MANUAL: &str = "manual";
    pub const SCHEDULED: &str = "scheduled";
    /// Made automatically before a restore overwrites the current data.
    pub const BEFORE_RESTORE: &str = "before_restore";
}

#[derive(serde::Serialize)]
pub struct BackupFile {
    pub name: String,
    pub size: u64,
}

struct Contents {
    database: bool,
    volumes: Vec<String>,
}

fn app_dir(state: &AppState, app_id: &str) -> PathBuf {
    state.config.backup_dir.join(app_id)
}

fn backup_dir(state: &AppState, backup: &Backup) -> PathBuf {
    app_dir(state, &backup.application_id).join(&backup.id)
}

fn create_private_dir(dir: &Path) -> AppResult<()> {
    let mut builder = std::fs::DirBuilder::new();
    Ok(builder.recursive(true).mode(0o700).create(dir)?)
}

/// Folder of a backup in the remote storage.
fn remote_dir(backup: &Backup) -> String {
    format!("{}/{}/", backup.application_id, backup.id)
}

/// Files of a finished backup on this server.
pub fn files(state: &AppState, backup: &Backup) -> Vec<BackupFile> {
    let entries = std::fs::read_dir(backup_dir(state, backup));
    let mut files: Vec<BackupFile> = entries
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            Some(BackupFile {
                name: entry.file_name().into_string().ok()?,
                size: entry.metadata().ok()?.len(),
            })
        })
        .collect();
    files.sort_by(|a, b| a.name.cmp(&b.name));
    files
}

/// The path of one file. Only names that [`files`] lists are accepted.
pub fn file_path(state: &AppState, backup: &Backup, name: &str) -> AppResult<PathBuf> {
    if !files(state, backup).iter().any(|f| f.name == name) {
        return Err(Error::NotFound("There is no such file".into()));
    }
    Ok(backup_dir(state, backup).join(name))
}

async fn contents(state: &AppState, app: &Application) -> AppResult<Contents> {
    if !deploy::is_local(state, app).await? {
        return Err(Error::InvalidInput(
            "Backups only work for applications on the local server for now".into(),
        ));
    }
    let docker = state.docker()?;
    let name = database::container_name(&app.id);
    let contents = Contents {
        database: app.database_kind.is_some()
            && docker.container_state(&name).await? != ContainerState::Missing,
        volumes: docker.volumes(&deploy::volume_prefixes(&app.id)).await?,
    };
    if !contents.database && contents.volumes.is_empty() {
        return Err(Error::InvalidInput(
            "There is nothing to back up: the application has no database and no volumes, or was \
             not deployed yet"
                .into(),
        ));
    }
    Ok(contents)
}

/// Why this application cannot be backed up, if so.
pub async fn problem(state: &AppState, app: &Application) -> Option<String> {
    contents(state, app).await.err().map(|e| e.to_string())
}

/// Record a backup and make it in the background.
pub async fn start(state: &AppState, app: &Application, kind: &str) -> AppResult<Backup> {
    contents(state, app).await?;
    let backup = new_backup(state, app, kind).await?;
    let (state, task) = (state.clone(), backup.clone());
    tokio::spawn(async move {
        // Deployments replace the containers this works with.
        let lock = state.deploy_locks.get(&task.application_id);
        let guard = lock.lock().await;
        let has_storage = StorageConfig::load(&state.db)
            .await
            .is_ok_and(|c| c.is_some());
        let made = make(&state, &task, has_storage).await;
        drop(guard);
        if made.is_ok() && has_storage {
            upload(&state, &task).await;
        }
    });
    Ok(backup)
}

/// Copy a finished backup to the remote storage and record the result. The caller has marked it as
/// uploading.
async fn upload(state: &AppState, backup: &Backup) {
    let result = async {
        let storage = Storage::open(&state.db).await?;
        let storage = storage.ok_or_else(|| Error::Failed("The storage was turned off".into()))?;
        upload_files(state, backup, &storage).await?;
        AppResult::Ok(storage)
    }
    .await;
    let error = result.as_ref().err().map(|e| e.to_string());
    if let Some(error) = &error {
        tracing::warn!("Uploading backup {}: {error}", backup.id);
    }
    match state.db.finish_upload(&backup.id, error.as_deref()).await {
        Ok(true) => {}
        Ok(false) => {
            // The application was deleted meanwhile.
            if let Ok(storage) = result {
                if let Err(e) = storage.delete_all(&remote_dir(backup)).await {
                    tracing::warn!("Removing the upload of backup {}: {e}", backup.id);
                }
            }
        }
        Err(e) => tracing::warn!("Uploading backup {}: {e}", backup.id),
    }
}

/// Mark a backup as uploading, then upload it in the background.
async fn upload_in_background(state: &AppState, backup: &Backup) -> AppResult<()> {
    if state.db.begin_upload(&backup.id).await? {
        let (state, backup) = (state.clone(), backup.clone());
        tokio::spawn(async move { upload(&state, &backup).await });
    }
    Ok(())
}

async fn upload_files(state: &AppState, backup: &Backup, storage: &Storage) -> AppResult<()> {
    let files = files(state, backup);
    if files.is_empty() {
        return Err(Error::Failed("The files of this backup are gone".into()));
    }
    for file in files {
        let source = backup_dir(state, backup).join(&file.name);
        let target = format!("{}{}", remote_dir(backup), file.name);
        storage.upload(&source, &target).await?;
    }
    Ok(())
}

/// Upload an existing backup in the background, e.g. after the storage could not be reached.
pub async fn start_upload(state: &AppState, backup: &Backup) -> AppResult<()> {
    if Storage::open(&state.db).await?.is_none() {
        return Err(Error::InvalidInput(
            "No storage is set up in Settings > Backup storage".into(),
        ));
    }
    if backup.status != "success" || in_use(backup) {
        return Err(Error::InvalidInput("This backup is in use".into()));
    }
    upload_in_background(state, backup).await
}

/// Get the files of a backup that only exists in the remote storage.
async fn fetch(state: &AppState, backup: &Backup) -> AppResult<()> {
    let gone = || Error::Failed("The files of this backup are gone".into());
    let storage = Storage::open(&state.db).await?.ok_or_else(gone)?;
    let folder = remote_dir(backup);
    let paths = storage.list(&folder).await?;
    let part = app_dir(state, &backup.application_id).join(format!("{}.part", backup.id));
    remove_dir(&part)?;
    create_private_dir(&part)?;
    for path in &paths {
        // Names come from outside, so make sure that they stay in the directory.
        let name = path.strip_prefix(&folder).unwrap_or_default();
        if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\']) {
            continue;
        }
        storage.download(path, &part.join(name)).await?;
    }
    let target = backup_dir(state, backup);
    remove_dir(&target)?;
    std::fs::rename(&part, &target)?;
    if files(state, backup).is_empty() {
        return Err(gone());
    }
    Ok(())
}

async fn new_backup(state: &AppState, app: &Application, kind: &str) -> AppResult<Backup> {
    let id = Uuid::new_v4().to_string();
    state.db.create_backup(&id, &app.id, kind).await?;
    state.db.get_backup(&id).await
}

/// Make a recorded backup and save the result. The caller holds the deployment lock. With
/// `then_upload`, a successful backup is marked as uploading in the same step.
async fn make(state: &AppState, backup: &Backup, then_upload: bool) -> AppResult<()> {
    let dir = backup_dir(state, backup);
    let result = async {
        let app = state.db.get_application(&backup.application_id).await?;
        create_private_dir(&dir)?;
        write(state, &app, &dir).await
    }
    .await;
    let error = result.as_ref().err().map(|e| e.to_string());
    if let Some(error) = &error {
        tracing::warn!("Backup of application {}: {error}", backup.application_id);
        let _ = std::fs::remove_dir_all(&dir);
    }
    let size = files(state, backup).iter().map(|f| f.size).sum();
    state
        .db
        .finish_backup(&backup.id, error.as_deref(), size, then_upload)
        .await?;
    if let Err(e) = prune(state, &backup.application_id).await {
        tracing::warn!("Removing old backups: {e}");
    }
    result
}

async fn write(state: &AppState, app: &Application, dir: &Path) -> AppResult<()> {
    let docker = state.docker()?;
    let contents = contents(state, app).await?;
    if contents.database {
        let container = database::container_name(&app.id);
        let script = database::dump_script(app.database_kind.as_deref().unwrap_or_default())?;
        let target = dir.join(DATABASE_FILE);
        let was_running = docker.container_state(&container).await? != ContainerState::Stopped;
        database::ensure_running(state, app).await?;
        let name = container.clone();
        let result = blocking(move || files::save(&mut files::exec(&name, script), &target)).await;
        if !was_running {
            docker.stop_container(&container).await?;
        }
        result?;
    }
    if contents.volumes.is_empty() {
        return Ok(());
    }
    // Nothing may write while files are being copied, or they would not fit together.
    let users = docker.running_containers_using(&contents.volumes).await?;
    let mut paused = Vec::new();
    let mut result = Ok(());
    for id in &users {
        result = docker.pause_container(id).await;
        if result.is_err() {
            break;
        }
        paused.push(id);
    }
    if result.is_ok() {
        let dir = dir.to_path_buf();
        result = blocking(move || {
            contents.volumes.iter().try_for_each(|volume| {
                let target = dir.join(format!("{volume}{VOLUME_SUFFIX}"));
                files::save_volume(volume, &target)
            })
        })
        .await;
    }
    for id in paused {
        if let Err(e) = docker.unpause_container(id).await {
            tracing::error!("Container {id} is still paused after a backup: {e}");
        }
    }
    result
}

/// Put the data of a backup back, in the background.
pub async fn start_restore(state: &AppState, app: &Application, backup: &Backup) -> AppResult<()> {
    if backup.status != "success" {
        return Err(Error::InvalidInput("This backup is not complete".into()));
    }
    if !deploy::is_local(state, app).await? {
        return Err(Error::InvalidInput(
            "Move the application back to the local server first".into(),
        ));
    }
    state.docker()?;
    if !state.db.begin_restore(&backup.id).await? {
        return Err(Error::InvalidInput(
            "This backup is already being restored".into(),
        ));
    }
    let (state, app_id, backup) = (state.clone(), app.id.clone(), backup.clone());
    tokio::spawn(async move {
        let lock = state.deploy_locks.get(&app_id);
        let guard = lock.lock().await;
        let result = restore(&state, &app_id, &backup).await;
        drop(guard);
        let error = result.err().map(|e| e.to_string());
        if let Some(error) = &error {
            tracing::warn!("Restoring application {app_id}: {error}");
        }
        if let Err(e) = state.db.finish_restore(&backup.id, error.as_deref()).await {
            tracing::warn!("Restoring application {app_id}: {e}");
        }
    });
    Ok(())
}

async fn restore(state: &AppState, app_id: &str, backup: &Backup) -> AppResult<()> {
    let app = state.db.get_application(app_id).await?;
    let docker = state.docker()?;
    let dir = backup_dir(state, backup);
    if files(state, backup).is_empty() {
        fetch(state, backup).await?;
    }
    let paths: Vec<PathBuf> = files(state, backup)
        .iter()
        .map(|f| dir.join(&f.name))
        .collect();
    blocking(move || paths.iter().try_for_each(|p| files::verify(p))).await?;

    // Without data there is nothing to lose, e.g. after a volume was removed by hand.
    let safety = match contents(state, &app).await {
        Ok(_) => {
            let safety = new_backup(state, &app, kinds::BEFORE_RESTORE).await?;
            make(state, &safety, false).await.map_err(|e| {
                Error::Failed(format!(
                    "Nothing was changed, because the current data could not be backed up: {e}"
                ))
            })?;
            Some(safety)
        }
        Err(_) => None,
    };

    let all = docker
        .containers_of_app(&deploy::volume_prefixes(app_id), false)
        .await?;
    let mut stopped = docker
        .containers_of_app(&deploy::volume_prefixes(app_id), true)
        .await?;
    for id in &stopped {
        docker.stop_container(id).await?;
    }
    if stopped.is_empty() && app.status == "running" {
        // An earlier restore was interrupted after stopping them.
        stopped = all;
    }
    let mut result = read(state, &app, &dir).await;
    if let (Err(e), Some(safety)) = (&result, &safety) {
        let message = match read(state, &app, &backup_dir(state, safety)).await {
            Ok(()) => format!("{e}\nThe previous data was put back."),
            Err(again) => format!(
                "{e}\nPutting the previous data back failed too: {again}\n\
                 It is in the backup made before this restore."
            ),
        };
        result = Err(Error::Failed(message));
    }
    for id in &stopped {
        docker.start_container(id).await?;
    }
    if let Some(safety) = safety {
        if StorageConfig::load(&state.db).await?.is_some() {
            upload_in_background(state, &safety).await?;
        }
    }
    result
}

/// Overwrite the application's data with the files in `dir`.
async fn read(state: &AppState, app: &Application, dir: &Path) -> AppResult<()> {
    let source = dir.join(DATABASE_FILE);
    if source.exists() {
        let kind = app.database_kind.as_deref().unwrap_or_default();
        let script = database::load_script(kind)?;
        database::ensure_running(state, app).await?;
        let container = database::container_name(&app.id);
        blocking(move || files::load(&mut files::exec(&container, script), &source)).await?;
    }
    let dir = dir.to_path_buf();
    blocking(move || {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(volume) = name.strip_suffix(VOLUME_SUFFIX) {
                files::load_volume(volume, &entry.path())?;
            }
        }
        Ok(())
    })
    .await
}

fn in_use(backup: &Backup) -> bool {
    backup.status == "running"
        || backup.restore_status.as_deref() == Some("running")
        || backup.remote_status.as_deref() == Some("uploading")
}

/// Delete a backup here and in the remote storage.
pub async fn delete(state: &AppState, backup: &Backup) -> AppResult<()> {
    if in_use(backup) {
        return Err(Error::InvalidInput("This backup is in use".into()));
    }
    if backup.remote_status.is_some() {
        if let Some(storage) = Storage::open(&state.db).await? {
            storage.delete_all(&remote_dir(backup)).await?;
        }
    }
    remove_dir(&backup_dir(state, backup))?;
    state.db.delete_backup(&backup.id).await
}

/// Delete the files of all backups of a deleted application.
pub async fn delete_all(state: &AppState, app_id: &str) -> AppResult<()> {
    remove_dir(&app_dir(state, app_id))?;
    match Storage::open(&state.db).await? {
        Some(storage) => storage.delete_all(&format!("{app_id}/")).await,
        None => Ok(()),
    }
}

fn remove_dir(dir: &Path) -> AppResult<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

/// Automatic backups beyond the number to keep. Manual ones stay until someone deletes them.
async fn prune(state: &AppState, app_id: &str) -> AppResult<()> {
    let app = state.db.get_application(app_id).await?;
    for backup in state
        .db
        .get_surplus_backups(app_id, app.backup_keep)
        .await?
    {
        // Free the disk even if the storage cannot be reached. The next backup tries again.
        remove_dir(&backup_dir(state, &backup))?;
        delete(state, &backup).await?;
    }
    Ok(())
}

pub async fn run_due(state: &AppState, since: DateTime<Utc>, now: DateTime<Utc>) -> AppResult<()> {
    for app in state.db.get_applications_with_backup_schedule().await? {
        let expression = app.backup_schedule.as_deref().unwrap_or_default();
        let due = cron::parse(expression).is_ok_and(|s| cron::is_due(&s, since, now));
        if due {
            if let Err(e) = start(state, &app, kinds::SCHEDULED).await {
                tracing::warn!("Scheduled backup of {}: {e}", app.name);
            }
        }
    }
    Ok(())
}

/// Copy LightPup's own database once a day. Without it, the applications' settings and passwords
/// would be lost with the disk's `lightpup.db`.
pub async fn own_database(state: &AppState, now: DateTime<Utc>) -> AppResult<()> {
    let dir = state.config.backup_dir.join("lightpup");
    let target = dir.join(format!("lightpup-{}.db", now.format("%Y-%m-%d")));
    if target.exists() {
        return Ok(());
    }
    create_private_dir(&dir)?;
    let part = dir.join("unfinished.db");
    if part.exists() {
        std::fs::remove_file(&part)?;
    }
    state.db.copy_to(&part).await?;
    std::fs::rename(&part, &target)?;
    for old in own_copies(&dir)?.iter().rev().skip(KEEP_OWN) {
        std::fs::remove_file(old)?;
    }
    Ok(())
}

/// Local copies of LightPup's database, oldest first.
fn own_copies(dir: &Path) -> AppResult<Vec<PathBuf>> {
    let mut copies: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("lightpup-") && name.ends_with(".db")
        })
        .collect();
    copies.sort();
    Ok(copies)
}

/// Keeps copies of LightPup's own database, here and in the remote storage.
pub async fn keep_own_database(state: AppState) {
    let mut interval = tokio::time::interval(std::time::Duration::from_secs(600));
    loop {
        interval.tick().await;
        let result = async {
            own_database(&state, Utc::now()).await?;
            upload_own_database(&state).await
        };
        if let Err(e) = result.await {
            tracing::warn!("Copying LightPup's database: {e}");
        }
    }
}

/// Upload the newest local copy, unless it is there already.
pub async fn upload_own_database(state: &AppState) -> AppResult<()> {
    let Some(storage) = Storage::open(&state.db).await? else {
        return Ok(());
    };
    let Some(newest) = own_copies(&state.config.backup_dir.join("lightpup"))?.pop() else {
        return Ok(());
    };
    let name = newest.file_name().unwrap_or_default().to_string_lossy();
    let path = format!("lightpup/{name}");
    let mut stored = storage.list("lightpup/lightpup-").await?;
    if stored.contains(&path) {
        return Ok(());
    }
    storage.upload(&newest, &path).await?;
    stored.push(path);
    stored.sort();
    for old in stored.iter().rev().skip(KEEP_OWN) {
        storage.delete(old).await?;
    }
    Ok(())
}

/// Clean up after a crash or restart in the middle of a backup or restore.
pub async fn recover(state: &AppState) -> AppResult<()> {
    for backup in state.db.get_unfinished_backups().await? {
        let prefixes = deploy::volume_prefixes(&backup.application_id);
        if let Ok(docker) = state.docker() {
            // A leftover helper could still be writing.
            for volume in docker.volumes(&prefixes).await? {
                docker
                    .remove_container(&files::helper_name(&volume))
                    .await?;
            }
        }
        if backup.status == "running" {
            remove_dir(&backup_dir(state, &backup))?;
            let error = Some("LightPup was restarted during this backup");
            state.db.finish_backup(&backup.id, error, 0, false).await?;
            if let Ok(docker) = state.docker() {
                for id in docker.containers_of_app(&prefixes, true).await? {
                    // Fails for containers that are not paused.
                    let _ = docker.unpause_container(&id).await;
                }
            }
        }
        if backup.remote_status.as_deref() == Some("uploading") {
            let error = Some("LightPup was restarted during this upload");
            state.db.finish_upload(&backup.id, error).await?;
        }
        if backup.restore_status.as_deref() == Some("running") {
            let error = "LightPup was restarted during this restore. The data may be incomplete \
                         and the application stopped: restore again.";
            state.db.finish_restore(&backup.id, Some(error)).await?;
        }
    }
    Ok(())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Internal(e.to_string()))?
}

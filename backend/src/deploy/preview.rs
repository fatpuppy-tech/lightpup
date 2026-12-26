//! Previews: a branch, built and running on this machine under its own address.
//!
//! A preview never uses the application's data: it has no volumes, and instead of the managed
//! database it gets an empty one of its own.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::log::DeployLog;
use super::{allocate_ports, build, container_env, database, local, network_name, short_id, slug};
use crate::db::{Application, PreviewEnvironment};
use crate::docker::ContainerSpec;
use crate::{AppResult, AppState, Error};

/// Previews of pull requests go away this long after the last push, in case nobody tells us that the
/// pull request was closed.
const PULL_REQUEST_DAYS: i64 = 30;

/// Also the name of its images.
fn container_name(preview_id: &str) -> String {
    format!("lightpup-preview-{preview_id}")
}

fn in_days(days: i64) -> DateTime<Utc> {
    Utc::now() + Duration::days(days)
}

/// Host name for a preview. A DNS label holds 63 characters, 9 of which go to the id.
fn host(branch: &str, id: &str, domain: &str) -> String {
    let name: String = slug(branch).chars().take(50).collect();
    let id = &id[..8];
    if name.is_empty() {
        format!("{id}.{domain}")
    } else {
        format!("{name}-{id}.{domain}")
    }
}

/// Preview `branch`, or update the preview it already has. Builds in the background.
pub async fn start(
    state: &AppState,
    app: &Application,
    branch: &str,
    expires_in_days: Option<i64>,
) -> AppResult<PreviewEnvironment> {
    let expires_at = match expires_in_days {
        Some(days) if (1..=365).contains(&days) => Some(in_days(days)),
        Some(_) => {
            return Err(Error::InvalidInput(
                "expires_in_days must be between 1 and 365".into(),
            ))
        }
        None => None,
    };
    create(state, app, branch, expires_at, None).await
}

pub async fn start_for_pull_request(
    state: &AppState,
    app: &Application,
    branch: &str,
    number: i64,
) -> AppResult<PreviewEnvironment> {
    let expires_at = Some(in_days(PULL_REQUEST_DAYS));
    create(state, app, branch, expires_at, Some(number)).await
}

async fn create(
    state: &AppState,
    app: &Application,
    branch: &str,
    expires_at: Option<DateTime<Utc>>,
    pull_request: Option<i64>,
) -> AppResult<PreviewEnvironment> {
    if app.repo_url.is_none() || app.is_compose() {
        return Err(Error::InvalidInput(
            "Previews need an application that is built from a repository".into(),
        ));
    }
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(Error::InvalidInput("Branch is required".into()));
    }
    let expires_at = expires_at.map(|t| t.to_rfc3339());
    let previews = state.db.get_previews(&app.id).await?;
    let id = match previews.into_iter().find(|p| p.branch == branch) {
        Some(preview) => {
            state
                .db
                .renew_preview(&preview.id, expires_at.as_deref(), pull_request)
                .await?;
            preview.id
        }
        None => {
            let id = Uuid::new_v4().to_string();
            let url = host(branch, &id, &state.config.preview_domain);
            state
                .db
                .create_preview(
                    &id,
                    &app.id,
                    branch,
                    &url,
                    expires_at.as_deref(),
                    pull_request,
                )
                .await?;
            id
        }
    };
    rebuild(state, &id).await
}

/// Build the newest commit of the branch in the background and replace the running container.
pub async fn rebuild(state: &AppState, preview_id: &str) -> AppResult<PreviewEnvironment> {
    state
        .db
        .update_preview_status(preview_id, "pending", None)
        .await?;
    let preview = state.db.get_preview(preview_id).await?;
    let (state, id) = (state.clone(), preview.id.clone());
    tokio::spawn(async move {
        let lock = state.deploy_locks.get(&id);
        let _guard = lock.lock().await;
        let mut log = DeployLog::for_preview(state.db.clone(), id.clone());
        let result = run(&state, &id, &mut log).await;
        log.finish(result).await;
    });
    Ok(preview)
}

/// The branch was pushed: rebuild its preview.
pub async fn pushed(state: &AppState, app: &Application, branch: &str) -> AppResult<()> {
    let previews = state.db.get_previews(&app.id).await?;
    for preview in previews.iter().filter(|p| p.branch == branch) {
        if preview.pull_request.is_some() {
            let expires_at = in_days(PULL_REQUEST_DAYS).to_rfc3339();
            state
                .db
                .renew_preview(&preview.id, Some(&expires_at), None)
                .await?;
        }
        rebuild(state, &preview.id).await?;
    }
    Ok(())
}

async fn run(state: &AppState, preview_id: &str, log: &mut DeployLog) -> AppResult<()> {
    // Read again: they may have changed or gone while this build was waiting.
    let preview = state.db.get_preview(preview_id).await?;
    let app = state.db.get_application(&preview.application_id).await?;
    let docker = state.docker()?;
    let name = container_name(&preview.id);
    let build_id = Uuid::new_v4().to_string();
    let image = format!("{name}:{}", short_id(&build_id));

    build::build(state, &app, Some(&preview.branch), &image, log).await?;
    // Deleted while it was being built?
    state.db.get_preview(preview_id).await?;

    let env = environment(state, &app, &preview).await?;
    let own_database = database::container_name(&preview.id);
    if env.values().any(|v| v.contains(&own_database)) {
        database::start(state, &app, &preview.id, log).await?;
    }
    let [host_port] = allocate_ports(state).await?;
    log.line("Starting the container").await;
    let started = async {
        // Replaces the previous container of this name.
        docker
            .run(&ContainerSpec {
                name: name.clone(),
                image: image.clone(),
                port: Some((host_port, app.port)),
                env,
                network: network_name(&app),
                ..Default::default()
            })
            .await
            .map_err(|e| Error::Failed(format!("Could not start the container: {e}")))?;
        local::wait_until_ready(docker, &app, &name, host_port, log).await
    }
    .await;
    if let Err(e) = started {
        local::log_output(docker, &name, log).await;
        docker.remove_container(&name).await?;
        state.db.set_preview_port(&preview.id, None).await?;
        docker.remove_old_images(&name, &[]).await?;
        return Err(e);
    }
    state
        .db
        .set_preview_port(&preview.id, Some(host_port))
        .await?;
    docker.remove_old_images(&name, &[image]).await
}

/// The application's variables with its database replaced by the preview's own, and then the
/// variables that are only for previews.
async fn environment(
    state: &AppState,
    app: &Application,
    preview: &PreviewEnvironment,
) -> AppResult<BTreeMap<String, String>> {
    let mut env = container_env(state, app).await?;
    if app.database_kind.is_some() {
        let theirs = database::container_name(&app.id);
        let own = database::container_name(&preview.id);
        for value in env.values_mut() {
            *value = value.replace(&theirs, &own);
        }
    }
    for var in state.db.list_preview_env(&app.id).await? {
        env.insert(var.key, var.value);
    }
    Ok(env)
}

/// Delete a preview. Its containers go in the background, because a build may have to finish first.
pub async fn remove(state: &AppState, preview: PreviewEnvironment) -> AppResult<()> {
    state.db.delete_preview(&preview.id).await?;
    let state = state.clone();
    tokio::spawn(async move { clean_up(&state, &preview).await });
    Ok(())
}

/// Remove everything a deleted preview was using. Best effort.
pub(super) async fn clean_up(state: &AppState, preview: &PreviewEnvironment) {
    // Usually there is none.
    let _ = state.tls.delete(&preview.url);
    let Ok(docker) = state.docker() else { return };
    let lock = state.deploy_locks.get(&preview.id);
    let _guard = lock.lock().await;
    let name = container_name(&preview.id);
    let database = database::container_name(&preview.id);
    for result in [
        docker.remove_container(&name).await,
        docker.remove_container(&database).await,
        docker.delete_volumes(&database).await,
        docker.remove_old_images(&name, &[]).await,
    ] {
        if let Err(e) = result {
            tracing::warn!("Removing preview {}: {e}", preview.url);
        }
    }
}

pub async fn remove_expired(state: &AppState) -> AppResult<()> {
    for preview in state.db.get_expired_previews().await? {
        tracing::info!("Removing expired preview {}", preview.url);
        remove(state, preview).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::host;

    #[test]
    fn host_names_are_valid() {
        let id = "0a1b2c3d-0000";
        for (branch, expected) in [
            ("feature/Login_2", "feature-login-2-0a1b2c3d.p.test"),
            ("日本", "0a1b2c3d.p.test"),
        ] {
            assert_eq!(host(branch, id, "p.test"), expected);
        }
        let long = host(&"x".repeat(200), id, "p.test");
        assert!(long.split('.').next().unwrap().len() <= 63);
    }
}

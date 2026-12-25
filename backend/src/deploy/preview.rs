use uuid::Uuid;

use super::log::DeployLog;
use super::{allocate_ports, build, container_env, image_repository, network_name, short_id, slug};
use crate::db::{Application, PreviewEnvironment};
use crate::docker::ContainerSpec;
use crate::{AppResult, AppState, Error};

fn image(preview: &PreviewEnvironment) -> String {
    format!(
        "{}-preview:{}",
        image_repository(&preview.application_id),
        short_id(&preview.id)
    )
}

/// Create a preview of `branch` and build it in the background.
pub async fn start(
    state: &AppState,
    app: Application,
    branch: &str,
    expires_in_days: Option<i64>,
) -> AppResult<PreviewEnvironment> {
    if app.repo_url.is_none() {
        return Err(Error::InvalidInput(
            "Previews need an application that is built from a repository".into(),
        ));
    }
    let branch = branch.trim();
    if branch.is_empty() {
        return Err(Error::InvalidInput("Branch is required".into()));
    }
    let id = Uuid::new_v4().to_string();
    // A DNS label holds 63 characters, 9 of which go to the id.
    let name: String = slug(branch).chars().take(50).collect();
    let url = format!("{name}-{}.preview.localhost", &id[..8]);
    let expires_at = match expires_in_days {
        Some(days) if (1..=365).contains(&days) => {
            Some((chrono::Utc::now() + chrono::Duration::days(days)).to_rfc3339())
        }
        Some(_) => {
            return Err(Error::InvalidInput(
                "expires_in_days must be between 1 and 365".into(),
            ))
        }
        None => None,
    };
    state
        .db
        .create_preview(&id, &app.id, branch, &url, expires_at.as_deref())
        .await?;
    let preview = state.db.get_preview(&id).await?;

    let (state, task) = (state.clone(), preview.clone());
    tokio::spawn(async move {
        if let Err(e) = run(&state, &app, &task).await {
            tracing::warn!("Preview {} failed: {e}", task.id);
            let _ = state.db.update_preview_status(&task.id, "failed").await;
        }
    });
    Ok(preview)
}

async fn run(state: &AppState, app: &Application, preview: &PreviewEnvironment) -> AppResult<()> {
    let docker = state.docker()?;
    let mut log = DeployLog::new(state.db.clone(), None);
    let image = image(preview);
    if let Err(e) = build::build(state, app, Some(&preview.branch), &image, &mut log).await {
        tracing::warn!("Preview {} build log:\n{}", preview.id, log.into_text());
        return Err(e);
    }
    let [host_port] = allocate_ports(state).await?;
    let container = docker
        .run(&ContainerSpec {
            name: format!("lightpup-preview-{}", preview.id),
            image,
            port: Some((host_port, app.port)),
            env: container_env(state, app).await?,
            network: network_name(app),
            ..Default::default()
        })
        .await?;
    state
        .db
        .update_preview_container(&preview.id, host_port, &container, "running")
        .await?;
    // Deleted while it was being built?
    if state.db.get_preview(&preview.id).await.is_err() {
        docker.remove_container(&container).await?;
    }
    Ok(())
}

pub async fn remove(state: &AppState, preview: &PreviewEnvironment) -> AppResult<()> {
    if let (Some(container), Ok(docker)) = (&preview.container_id, state.docker()) {
        docker.remove_container(container).await?;
        let repository = image(preview);
        let repository = repository.split(':').next().unwrap_or_default();
        let keep: Vec<String> = state
            .db
            .get_previews(&preview.application_id)
            .await?
            .iter()
            .filter(|p| p.id != preview.id)
            .map(image)
            .collect();
        docker.remove_old_images(repository, &keep).await?;
    }
    state.db.delete_preview(&preview.id).await
}

pub async fn remove_expired(state: &AppState) -> AppResult<()> {
    for preview in state.db.get_expired_previews().await? {
        tracing::info!("Removing expired preview {}", preview.url);
        remove(state, &preview).await?;
    }
    Ok(())
}

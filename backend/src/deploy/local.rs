use std::time::Duration;

use tokio::process::Command;

use super::log::DeployLog;
use super::{
    app_volumes, compose_policy, container_env, container_names, database, network_name, slot_port,
    slug,
};
use crate::db::Application;
use crate::docker::{ContainerSpec, ContainerState, DockerManager};
use crate::{AppResult, AppState, Error};

/// Pull an image and return a reference that keeps pointing at exactly this version.
pub(super) async fn pull(
    docker: &DockerManager,
    image: &str,
    log: &mut DeployLog,
) -> AppResult<String> {
    log.line(&format!("Pulling {image}")).await;
    if let Err(e) = docker.pull_image(image).await {
        if !docker.image_exists(image).await {
            return Err(Error::Failed(format!("Could not pull {image}: {e}")));
        }
        log.line(&format!("Pull failed ({e}); using the local copy"))
            .await;
    }
    let digest = docker.image_digest(image).await;
    Ok(digest.unwrap_or_else(|| image.to_string()))
}

/// Replace the running container with one of `image`.
///
/// Normally blue-green: the new container starts next to the old one and only takes over once it is
/// up, so a bad version never receives traffic. Applications with volumes are stopped first,
/// because two processes writing the same files (say, two PostgreSQL servers) would corrupt them;
/// the old container is started again if the new one fails.
pub(super) async fn deploy(
    state: &AppState,
    app: &Application,
    image: &str,
    deployment_id: &str,
    log: &mut DeployLog,
) -> AppResult<()> {
    let docker = state.docker()?;
    if app.database_kind.is_some() {
        database::start(state, app, &app.id, log).await?;
    }
    let [old, new] = container_names(app);
    let slot = if app.live_slot == "secondary" {
        "primary"
    } else {
        "secondary"
    };
    // A failed attempt may have left a container that still holds the port.
    docker.remove_container(&new).await?;
    let host_port = slot_port(state, app, slot).await?;
    let spec = ContainerSpec {
        name: new.clone(),
        image: image.to_string(),
        port: Some((host_port, app.port)),
        env: container_env(state, app).await?,
        volumes: app_volumes(app)?,
        network: network_name(app),
        alias: Some(slug(&app.name)),
        health_command: None,
    };

    let exclusive = !spec.volumes.is_empty();
    if exclusive {
        log.line("Stopping the current container (the app has volumes)")
            .await;
        docker.stop_container(&old).await?;
    }
    log.line(&format!("Starting container on host port {host_port}"))
        .await;
    let started = async {
        docker
            .run(&spec)
            .await
            .map_err(|e| Error::Failed(format!("Could not start the container: {e}")))?;
        wait_until_ready(docker, app, &new, host_port, log).await?;
        state
            .db
            .set_live_slot(&app.id, slot, Some(deployment_id))
            .await
    }
    .await;

    if let Err(e) = started {
        log_output(docker, &new, log).await;
        docker.remove_container(&new).await?;
        if exclusive && docker.container_state(&old).await? != ContainerState::Missing {
            docker.start_container(&old).await?;
            log.line("Started the previous container again").await;
        } else {
            log.line("The previous version, if any, stays live").await;
        }
        return Err(e);
    }
    log.line("Traffic now goes to the new container").await;
    docker.remove_container(&old).await?;
    state.db.set_application_status(&app.id, "running").await
}

/// Show why a container failed.
pub(super) async fn log_output(docker: &DockerManager, container: &str, log: &mut DeployLog) {
    if let Ok(output) = docker.container_logs(container, 50).await {
        let output = output.trim_end();
        if !output.is_empty() {
            log.line(&format!("Last output of the container:\n{output}"))
                .await;
        }
    }
}

/// With a health path: wait for a successful response. Without: make sure it doesn't exit at once.
pub(super) async fn wait_until_ready(
    docker: &DockerManager,
    app: &Application,
    container: &str,
    host_port: u16,
    log: &mut DeployLog,
) -> AppResult<()> {
    let exited = || Error::Failed("The container exited right after starting".into());
    let still_running = || async {
        Ok::<_, Error>(
            docker.container_state(container).await? != ContainerState::Stopped
                && docker.restart_count(container).await? == 0,
        )
    };
    let Some(path) = app.health_path.as_deref().filter(|p| !p.is_empty()) else {
        tokio::time::sleep(Duration::from_secs(3)).await;
        return if still_running().await? {
            Ok(())
        } else {
            Err(exited())
        };
    };

    let url = format!(
        "http://127.0.0.1:{host_port}/{}",
        path.trim_start_matches('/')
    );
    log.line(&format!("Waiting for {url}")).await;
    let timeout = Duration::from_secs(app.health_timeout_secs.unwrap_or(5).clamp(1, 60).into());
    let client = reqwest::Client::builder()
        .timeout(timeout)
        .build()
        .map_err(|e| Error::Internal(e.to_string()))?;
    let mut last = String::new();
    for _ in 0..15 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        if !still_running().await? {
            return Err(exited());
        }
        last = match client.get(&url).send().await {
            Ok(res) if res.status().is_success() => {
                log.line("Health check passed").await;
                return Ok(());
            }
            Ok(res) => res.status().to_string(),
            Err(e) if e.is_timeout() => "timed out".into(),
            Err(_) => "no connection".into(),
        };
    }
    Err(Error::Failed(format!("Health check failed: {last}")))
}

fn compose_project(app: &Application) -> String {
    format!("lightpup-{}", app.id)
}

fn compose(app: &Application) -> Command {
    let mut command = Command::new("docker");
    command.args(["compose", "-p", &compose_project(app)]);
    command
}

pub(super) async fn compose_up(
    state: &AppState,
    app: &Application,
    log: &mut DeployLog,
) -> AppResult<()> {
    let content = app
        .docker_compose_content
        .as_deref()
        .ok_or_else(|| Error::Failed("The application has no Compose file".into()))?;
    let dir = tempfile::Builder::new()
        .prefix("lightpup-compose-")
        .tempdir()?;
    let file = dir.path().join("compose.yml");
    std::fs::write(&file, content)?;
    // Available for ${VARIABLE} in the Compose file.
    let env = compose_policy::environment(state.db.get_deploy_env(app).await?);
    let with_file = || {
        let mut command = compose(app);
        command.env_clear().envs(&env).arg("-f").arg(&file);
        command
    };
    if !app.compose_host_access {
        compose_policy::check_source(content)?;
        let mut config = with_file();
        let model = finish_compose(config.args(["config", "--format", "json"])).await?;
        compose_policy::check_model(&model, &compose_project(app), &network_name(app))?;
    }
    log.line("Starting the Compose project").await;
    let mut up = with_file();
    up.args(["up", "-d", "--pull", "always", "--remove-orphans"]);
    log.run("docker compose up", &mut up, None).await?;
    state.db.set_application_status(&app.id, "running").await
}

/// Runs `docker compose` commands that find the project by name, without its file.
async fn compose_output(app: &Application, args: &[&str]) -> AppResult<String> {
    finish_compose(compose(app).args(args)).await
}

async fn finish_compose(command: &mut Command) -> AppResult<String> {
    let output = command.kill_on_drop(true).output().await?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    if output.status.success() {
        Ok(text)
    } else {
        Err(Error::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

pub(super) async fn compose_logs(app: &Application, tail: usize) -> AppResult<String> {
    compose_output(app, &["logs", "--no-color", "--tail", &tail.to_string()]).await
}

/// Also deletes the project's volumes.
pub(super) async fn compose_down(app: &Application) -> AppResult<()> {
    compose_output(app, &["down", "--remove-orphans", "--volumes"])
        .await
        .map(drop)
}

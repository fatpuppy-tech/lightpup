//! Deployments: get an image (pull or build), then run it locally or on a remote server.
//!
//! - [`build`]: images from a Git repository or a pasted Dockerfile
//! - [`local`]: containers and Compose projects on this machine
//! - [`compose_policy`]: what Compose files may do without an admin's permission
//! - [`remote`]: containers on a server reached over SSH
//! - [`database`]: the managed database next to an application
//! - [`preview`]: short-lived containers for a branch

mod build;
mod compose_policy;
pub mod database;
mod local;
mod log;
pub mod preview;
mod remote;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use uuid::Uuid;

use crate::db::{Application, Deployment, Node, PreviewEnvironment};
use crate::{backup, ssh, AppResult, AppState, Error};
use log::DeployLog;

/// Images of this many deployments are kept for releasing an earlier version.
const KEEP_IMAGES: u32 = 5;

/// One lock per application: two deployments must never swap the same containers at once.
#[derive(Default)]
pub struct Locks(Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>);

impl Locks {
    pub fn get(&self, app_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.0.lock().unwrap_or_else(|e| e.into_inner());
        locks.entry(app_id.to_string()).or_default().clone()
    }
}

/// Record a deployment and run it in the background. It stays "pending" while another deployment
/// of the same application is running.
pub async fn start(state: &AppState, app: Application, version: String) -> AppResult<Deployment> {
    let id = Uuid::new_v4().to_string();
    let version = match version.trim() {
        "" => "latest".to_string(),
        v => v.to_string(),
    };
    state.db.create_deployment(&id, &app.id, &version).await?;
    let deployment = state.db.get_deployment(&id).await?;

    let state = state.clone();
    tokio::spawn(async move {
        let lock = state.deploy_locks.get(&app.id);
        let _guard = lock.lock().await;
        let mut log = DeployLog::new(state.db.clone(), Some(id.clone()));
        let result = run(&state, &app.id, &id, &version, &mut log).await;
        log.finish(result).await;
    });
    Ok(deployment)
}

async fn run(
    state: &AppState,
    app_id: &str,
    deployment_id: &str,
    version: &str,
    log: &mut DeployLog,
) -> AppResult<()> {
    // Read again: settings may have changed while this deployment was waiting.
    let app = &state.db.get_application(app_id).await?;
    log.line(&format!("Deploying {} ({version})", app.name))
        .await;

    let server = target_server(state, app).await?;
    if app.is_compose() {
        if server.is_some() {
            return Err(Error::Failed(
                "Docker Compose apps can only run on the local server for now".into(),
            ));
        }
        local::compose_up(state, app, log).await?;
        state.db.set_live_deployment(app_id, deployment_id).await?;
        return Ok(());
    }

    let built = app.repo_url.is_some() || app.dockerfile_content.is_some();
    let image = if built {
        let tag = format!("{}:{}", image_repository(app_id), short_id(deployment_id));
        build::build(state, app, None, &tag, log).await?;
        tag
    } else {
        image_reference(&app.image, version)
    };

    match server {
        Some(server) => {
            remote::deploy(state, app, &server, &image, built, log).await?;
            state.db.set_deployment_image(deployment_id, &image).await?;
            state.db.set_live_deployment(app_id, deployment_id).await?;
        }
        None => {
            let image = if built {
                image
            } else {
                local::pull(state.docker()?, &image, log).await?
            };
            state.db.set_deployment_image(deployment_id, &image).await?;
            local::deploy(state, app, &image, deployment_id, log).await?;
            remove_old_images(state, app_id).await;
        }
    }
    Ok(())
}

/// Run an earlier deployment's image again. Returns the log.
pub async fn release(
    state: &AppState,
    app: &Application,
    deployment: &Deployment,
) -> AppResult<String> {
    if app.is_compose() {
        return Err(Error::InvalidInput(
            "Docker Compose apps cannot be released to an earlier version".into(),
        ));
    }
    if target_server(state, app).await?.is_some() {
        return Err(Error::InvalidInput(
            "Release is only supported for local Docker. Deploy this version again instead.".into(),
        ));
    }
    let docker = state.docker()?;
    let image = match &deployment.image {
        Some(image) => image.clone(),
        // Deployments from before images were recorded.
        None if app.repo_url.is_some() => format!(
            "{}:{}",
            image_repository(&app.id),
            slug(&deployment.version)
        ),
        None => image_reference(&app.image, &deployment.version),
    };

    let lock = state.deploy_locks.get(&app.id);
    let _guard = lock.lock().await;
    let mut log = DeployLog::new(state.db.clone(), None);
    log.line(&format!("Releasing {} ({image})", deployment.version))
        .await;
    if !docker.image_exists(&image).await {
        if image.starts_with("lightpup-") {
            return Err(Error::Failed(format!(
                "The image of this version is no longer available. The last {KEEP_IMAGES} are kept."
            )));
        }
        docker
            .pull_image(&image)
            .await
            .map_err(|e| Error::Failed(format!("Could not pull {image}: {e}")))?;
    }
    match local::deploy(state, app, &image, &deployment.id, &mut log).await {
        Ok(()) => Ok(log.into_text()),
        Err(e) => Err(Error::Failed(format!("{}{e}", log.into_text()))),
    }
}

/// Containers of an application on this machine, the live one first.
fn container_names(app: &Application) -> [String; 2] {
    let name = |slot: &str| format!("lightpup-{}-{slot}", app.id);
    if app.live_slot == "secondary" {
        [name("secondary"), name("primary")]
    } else {
        [name("primary"), name("secondary")]
    }
}

/// Stop or start the live container without deploying.
pub async fn set_running(state: &AppState, app: &Application, running: bool) -> AppResult<()> {
    if app.is_compose() || target_server(state, app).await?.is_some() {
        return Err(Error::InvalidInput(
            "Start and stop are only supported for single containers on the local server".into(),
        ));
    }
    let docker = state.docker()?;
    let lock = state.deploy_locks.get(&app.id);
    let _guard = lock.lock().await;
    let [live, _] = container_names(app);
    if running {
        if app.live_deployment_id.is_none() {
            return Err(Error::InvalidInput("Deploy the application first".into()));
        }
        if app.database_kind.is_some() {
            docker
                .start_container(&database::container_name(&app.id))
                .await?;
        }
        docker.start_container(&live).await?;
    } else {
        docker.stop_container(&live).await?;
        if app.database_kind.is_some() {
            docker
                .stop_container(&database::container_name(&app.id))
                .await?;
        }
    }
    let status = if running { "running" } else { "stopped" };
    state.db.set_application_status(&app.id, status).await
}

/// Recent output of the running application.
pub async fn logs(state: &AppState, app: &Application, tail: usize) -> AppResult<String> {
    if let Some(server) = target_server(state, app).await? {
        return remote::logs(state, app, &server, tail).await;
    }
    if app.is_compose() {
        return local::compose_logs(app, tail).await;
    }
    let [live, _] = container_names(app);
    state.docker()?.container_logs(&live, tail).await
}

/// Remove everything an application runs, and its data: volumes, database and backups. Best effort, and independent of the database rows, which are usually gone by now.
pub async fn remove(state: &AppState, app: &Application, previews: &[PreviewEnvironment]) {
    let lock = state.deploy_locks.get(&app.id);
    let _guard = lock.lock().await;
    let warn = |what: &str, result: AppResult<()>| {
        if let Err(e) = result {
            tracing::warn!("Removing {what} of application {}: {e}", app.id);
        }
    };
    for p in previews {
        warn("a preview", preview::remove(state, p).await);
    }
    // Even when no deployment succeeded: a failed one can leave a container and volumes.
    match target_server(state, app).await {
        Ok(Some(server)) => warn(
            "remote container",
            remote::remove(state, app, &server).await,
        ),
        Ok(None) => {}
        Err(e) => warn("containers", Err(e)),
    }
    warn("backups", backup::delete_all(state, &app.id).await);
    if let Ok(docker) = state.docker() {
        if app.is_compose() {
            warn("Compose project", local::compose_down(app).await);
        }
        for name in container_names(app) {
            warn("container", docker.remove_container(&name).await);
        }
        let database = database::container_name(&app.id);
        warn("database", docker.remove_container(&database).await);
        for volumes in [volume_prefix(&app.id), database] {
            warn("volumes", docker.delete_volumes(&volumes).await);
        }
        let images = image_repository(&app.id);
        warn("images", docker.remove_old_images(&images, &[]).await);
    }
}

async fn remove_old_images(state: &AppState, app_id: &str) {
    let result = async {
        let keep: Vec<String> = state
            .db
            .get_deployments_paginated(app_id, KEEP_IMAGES, 0)
            .await?
            .into_iter()
            .filter_map(|d| d.image)
            .collect();
        let repository = image_repository(app_id);
        state.docker()?.remove_old_images(&repository, &keep).await
    };
    if let Err(e) = result.await {
        tracing::warn!("Cleaning up images of application {app_id}: {e}");
    }
}

/// The remote server an application runs on, or `None` for this machine: the assigned server, else
/// the first active one.
async fn target_server(state: &AppState, app: &Application) -> AppResult<Option<Node>> {
    let server = match &app.node_id {
        Some(id) => Some(state.db.get_node(id).await?),
        None => state
            .db
            .get_nodes()
            .await?
            .into_iter()
            .find(|n| n.is_active),
    };
    Ok(server.filter(ssh::is_remote))
}

/// Whether the application runs on this machine, where the proxy can reach it.
pub async fn is_local(state: &AppState, app: &Application) -> AppResult<bool> {
    Ok(target_server(state, app).await?.is_none())
}

/// Remove the network of a deleted project. Best effort.
pub async fn remove_network(state: &AppState, project_id: &str) {
    if let Ok(docker) = state.docker() {
        let name = format!("lightpup-{project_id}");
        if let Err(e) = docker.remove_network(&name).await {
            tracing::warn!("Removing network {name}: {e}");
        }
    }
}

/// Environment for the container. `PORT` tells most frameworks where to listen.
async fn container_env(state: &AppState, app: &Application) -> AppResult<BTreeMap<String, String>> {
    let mut env = state.db.get_deploy_env(app).await?;
    env.entry("PORT".into()).or_insert(app.port.to_string());
    Ok(env)
}

/// Applications of a project share a network, where they reach each other by name.
fn network_name(app: &Application) -> String {
    format!("lightpup-{}", app.project_id)
}

fn image_repository(app_id: &str) -> String {
    format!("lightpup-{app_id}")
}

fn short_id(id: &str) -> &str {
    id.get(..12).unwrap_or(id)
}

/// Lowercase, with everything but letters and digits replaced: safe for host names and image tags.
pub(crate) fn slug(value: &str) -> String {
    let slug: String = value
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    slug.trim_matches('-').to_string()
}

/// Apply a version to an image, unless the image already names a tag or digest.
fn image_reference(image: &str, version: &str) -> String {
    let name = image.rsplit('/').next().unwrap_or(image);
    if name.contains(':') || name.contains('@') {
        image.to_string()
    } else if version.is_empty() {
        format!("{image}:latest")
    } else {
        format!("{image}:{version}")
    }
}

/// Parse `name:/path/in/container` lines. Only named volumes: a host path would give the container
/// (and whoever can edit the application) access to the server's files.
pub fn parse_volumes(volumes: &str) -> AppResult<Vec<(String, String)>> {
    volumes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let valid_name = |n: &str| {
                !n.is_empty()
                    && n.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            };
            match line.split_once(':') {
                Some((name, path))
                    if valid_name(name)
                        && path.starts_with('/')
                        && path.len() > 1
                        && !path.contains([':', '\0']) =>
                {
                    Ok((name.to_string(), path.to_string()))
                }
                _ => Err(Error::InvalidInput(format!(
                    "Invalid volume \"{line}\": use name:/path/in/container"
                ))),
            }
        })
        .collect()
}

fn volume_prefix(app_id: &str) -> String {
    format!("lightpup-{app_id}-")
}

/// How names of an application's volumes and containers start: LightPup's own, and those of Compose.
pub fn volume_prefixes(app_id: &str) -> [String; 2] {
    [volume_prefix(app_id), format!("lightpup-{app_id}_")]
}

/// Volumes with names that are unique per application.
fn app_volumes(app: &Application) -> AppResult<Vec<(String, String)>> {
    let volumes = parse_volumes(app.volumes.as_deref().unwrap_or_default())?;
    Ok(volumes
        .into_iter()
        .map(|(name, path)| (format!("{}{name}", volume_prefix(&app.id)), path))
        .collect())
}

fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
}

/// The host port for a slot's next container. Moves the slot to another port if something else has
/// taken it: another program, or an application from before ports were assigned automatically.
async fn slot_port(state: &AppState, app: &Application, slot: &str) -> AppResult<u16> {
    let (port, other) = if slot == "secondary" {
        (app.port_staging, app.port_primary)
    } else {
        (app.port_primary, app.port_staging)
    };
    let reserved = state.db.get_used_host_ports(Some(&app.id)).await?;
    if port != other && !reserved.contains(&port) && port_is_free(port) {
        return Ok(port);
    }
    let [port] = allocate_ports(state).await?;
    state.db.set_slot_port(&app.id, slot, port).await?;
    Ok(port)
}

/// Pick `N` host ports that no application has reserved and nothing on this machine is using.
pub async fn allocate_ports<const N: usize>(state: &AppState) -> AppResult<[u16; N]> {
    let mut used = state.db.get_used_host_ports(None).await?;
    let mut ports = [0; N];
    for slot in &mut ports {
        *slot = (10_000..=u16::MAX)
            .find(|p| !used.contains(p) && port_is_free(*p))
            .ok_or_else(|| Error::Unavailable("No free host ports left".into()))?;
        used.insert(*slot);
    }
    Ok(ports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_references() {
        for (image, version, expected) in [
            ("nginx", "latest", "nginx:latest"),
            ("nginx", "", "nginx:latest"),
            ("nginx", "1.27", "nginx:1.27"),
            ("nginx:alpine", "1.27", "nginx:alpine"),
            ("registry:5000/team/app", "v2", "registry:5000/team/app:v2"),
            ("nginx@sha256:abc", "v2", "nginx@sha256:abc"),
        ] {
            assert_eq!(image_reference(image, version), expected);
        }
    }

    #[test]
    fn volumes() {
        assert_eq!(
            parse_volumes("data:/var/lib/data\n\n  cfg:/etc/app ").unwrap(),
            [
                ("data".to_string(), "/var/lib/data".to_string()),
                ("cfg".to_string(), "/etc/app".to_string())
            ]
        );
        for bad in [
            "/etc:/etc",
            "../x:/y",
            "data",
            "data:relative",
            "data:/a:rw",
            "data:/",
        ] {
            assert!(parse_volumes(bad).is_err(), "{bad}");
        }
    }
}

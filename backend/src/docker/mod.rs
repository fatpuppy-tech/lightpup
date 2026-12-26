//! Thin wrapper around the local Docker daemon.

use std::collections::{BTreeMap, HashMap};

use bollard::container::{
    Config, CreateContainerOptions, ListContainersOptions, LogsOptions, NetworkingConfig,
    RemoveContainerOptions, StopContainerOptions,
};
use bollard::errors::Error as DockerError;
use bollard::image::{CreateImageOptions, ListImagesOptions, RemoveImageOptions};
use bollard::network::CreateNetworkOptions;
use bollard::service::{
    ContainerSummary, EndpointSettings, HealthConfig, HostConfig, PortBinding, RestartPolicy,
    RestartPolicyNameEnum,
};
use bollard::volume::ListVolumesOptions;
use bollard::Docker;
use futures_util::StreamExt;

use crate::AppResult;

pub struct DockerManager {
    client: Docker,
}

/// Everything needed to run one container. Unset fields mean "Docker's default".
#[derive(Debug, Default)]
pub struct ContainerSpec {
    pub name: String,
    pub image: String,
    /// `(host, container)`
    pub port: Option<(u16, u16)>,
    pub env: BTreeMap<String, String>,
    /// `(named volume, path in container)`
    pub volumes: Vec<(String, String)>,
    pub network: String,
    /// Extra DNS name on the network.
    pub alias: Option<String>,
    /// Shell command Docker runs every few seconds to decide whether the container is healthy.
    pub health_command: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerState {
    Missing,
    Stopped,
    Running,
    /// Running, and its health command succeeds.
    Healthy,
}

fn ignore_missing<T: Default>(result: Result<T, DockerError>) -> AppResult<T> {
    match result {
        Err(DockerError::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(T::default()),
        // 304: already started / already stopped
        Err(DockerError::DockerResponseServerError {
            status_code: 304, ..
        }) => Ok(T::default()),
        other => Ok(other?),
    }
}

impl DockerManager {
    pub async fn new() -> AppResult<Self> {
        let client = Docker::connect_with_local_defaults()?;
        client.ping().await?;
        tracing::info!("Docker connected successfully");
        Ok(Self { client })
    }

    /// Create and start a container, replacing any existing one with the same name.
    pub async fn run(&self, spec: &ContainerSpec) -> AppResult<String> {
        self.ensure_network(&spec.network).await?;
        self.remove_container(&spec.name).await?;

        let mut exposed_ports = HashMap::new();
        let mut port_bindings = HashMap::new();
        if let Some((host, container)) = spec.port {
            let key = format!("{container}/tcp");
            exposed_ports.insert(key.clone(), HashMap::new());
            port_bindings.insert(
                key,
                Some(vec![PortBinding {
                    host_ip: Some("0.0.0.0".into()),
                    host_port: Some(host.to_string()),
                }]),
            );
        }
        let second = 1_000_000_000;
        let config = Config {
            image: Some(spec.image.clone()),
            env: Some(spec.env.iter().map(|(k, v)| format!("{k}={v}")).collect()),
            exposed_ports: Some(exposed_ports),
            healthcheck: spec.health_command.as_ref().map(|command| HealthConfig {
                test: Some(vec!["CMD-SHELL".into(), command.clone()]),
                interval: Some(3 * second),
                timeout: Some(5 * second),
                retries: Some(20),
                ..Default::default()
            }),
            host_config: Some(HostConfig {
                port_bindings: Some(port_bindings),
                binds: Some(
                    spec.volumes
                        .iter()
                        .map(|(name, path)| format!("{name}:{path}"))
                        .collect(),
                ),
                network_mode: Some(spec.network.clone()),
                restart_policy: Some(RestartPolicy {
                    name: Some(RestartPolicyNameEnum::UNLESS_STOPPED),
                    maximum_retry_count: None,
                }),
                ..Default::default()
            }),
            networking_config: Some(NetworkingConfig {
                endpoints_config: HashMap::from([(
                    spec.network.clone(),
                    EndpointSettings {
                        aliases: spec.alias.clone().map(|a| vec![a]),
                        ..Default::default()
                    },
                )]),
            }),
            ..Default::default()
        };
        let options = CreateContainerOptions {
            name: spec.name.clone(),
            platform: None,
        };
        let id = self
            .client
            .create_container(Some(options), config)
            .await?
            .id;
        self.start_container(&id).await?;
        Ok(id)
    }

    async fn ensure_network(&self, name: &str) -> AppResult<()> {
        if self
            .client
            .inspect_network::<String>(name, None)
            .await
            .is_ok()
        {
            return Ok(());
        }
        let options = CreateNetworkOptions {
            name,
            driver: "bridge",
            ..Default::default()
        };
        match self.client.create_network(options).await {
            // Another deployment of the project was faster.
            Err(DockerError::DockerResponseServerError {
                status_code: 409, ..
            }) => Ok(()),
            Err(e) => Err(e.into()),
            Ok(_) => Ok(()),
        }
    }

    pub async fn start_container(&self, name: &str) -> AppResult<()> {
        match self.client.start_container::<String>(name, None).await {
            Err(DockerError::DockerResponseServerError {
                status_code: 304, ..
            }) => Ok(()),
            other => Ok(other?),
        }
    }

    /// Stop a container; fine if it does not exist or is already stopped.
    pub async fn stop_container(&self, name: &str) -> AppResult<()> {
        let options = StopContainerOptions { t: 10 };
        ignore_missing(self.client.stop_container(name, Some(options)).await)
    }

    /// Remove a container, running or not; fine if it does not exist. Volumes are kept.
    pub async fn remove_container(&self, name: &str) -> AppResult<()> {
        let options = RemoveContainerOptions {
            force: true,
            ..Default::default()
        };
        ignore_missing(self.client.remove_container(name, Some(options)).await)
    }

    /// Fine if it does not exist.
    pub async fn remove_network(&self, name: &str) -> AppResult<()> {
        ignore_missing(self.client.remove_network(name).await)
    }

    /// Names of all volumes that start with one of `prefixes`.
    pub async fn volumes(&self, prefixes: &[String]) -> AppResult<Vec<String>> {
        let found = self.client.list_volumes::<String>(None).await?;
        let names = found
            .volumes
            .unwrap_or_default()
            .into_iter()
            .map(|v| v.name);
        let mut names: Vec<String> = names
            .filter(|name| prefixes.iter().any(|p| name.starts_with(p)))
            .collect();
        names.sort();
        Ok(names)
    }

    async fn containers(&self, all: bool) -> AppResult<Vec<ContainerSummary>> {
        let options = ListContainersOptions::<String> {
            all,
            ..Default::default()
        };
        Ok(self.client.list_containers(Some(options)).await?)
    }

    /// Ids of running containers that have one of these volumes.
    pub async fn running_containers_using(&self, volumes: &[String]) -> AppResult<Vec<String>> {
        let uses = |c: &ContainerSummary| {
            let mut mounts = c.mounts.iter().flatten();
            mounts.any(|m| m.name.as_ref().is_some_and(|name| volumes.contains(name)))
        };
        let containers = self.containers(false).await?.into_iter();
        Ok(containers.filter(uses).filter_map(|c| c.id).collect())
    }

    /// Ids of containers whose name, or whose volume's name, starts with one of `prefixes`.
    pub async fn containers_of_app(
        &self,
        prefixes: &[String],
        only_running: bool,
    ) -> AppResult<Vec<String>> {
        let matches = |name: &str| prefixes.iter().any(|p| name.starts_with(p));
        let belongs = |c: &ContainerSummary| {
            let mut names = c.names.iter().flatten();
            let mut mounts = c.mounts.iter().flatten();
            names.any(|n| matches(n.trim_start_matches('/')))
                || mounts.any(|m| m.name.as_deref().is_some_and(matches))
        };
        let containers = self.containers(!only_running).await?.into_iter();
        Ok(containers.filter(belongs).filter_map(|c| c.id).collect())
    }

    pub async fn pause_container(&self, id: &str) -> AppResult<()> {
        Ok(self.client.pause_container(id).await?)
    }

    pub async fn unpause_container(&self, id: &str) -> AppResult<()> {
        Ok(self.client.unpause_container(id).await?)
    }

    /// Delete all volumes whose name is or starts with `prefix`, including their data.
    pub async fn delete_volumes(&self, prefix: &str) -> AppResult<()> {
        let options = ListVolumesOptions {
            filters: HashMap::from([("name", vec![prefix])]),
        };
        let found = self.client.list_volumes(Some(options)).await?;
        for volume in found.volumes.unwrap_or_default() {
            // Docker's filter also matches in the middle of a name.
            if volume.name.starts_with(prefix) {
                ignore_missing(self.client.remove_volume(&volume.name, None).await)?;
            }
        }
        Ok(())
    }

    pub async fn container_state(&self, name: &str) -> AppResult<ContainerState> {
        let info = ignore_missing(self.client.inspect_container(name, None).await)?;
        let Some(state) = info.state else {
            return Ok(ContainerState::Missing);
        };
        // A crash-looping container is briefly "running" between restarts.
        if state.running != Some(true) || state.restarting == Some(true) {
            return Ok(ContainerState::Stopped);
        }
        let health = state.health.and_then(|h| h.status);
        Ok(match health.map(|h| h.to_string()).as_deref() {
            Some("healthy") => ContainerState::Healthy,
            _ => ContainerState::Running,
        })
    }

    /// How often Docker had to restart the container because it exited.
    pub async fn restart_count(&self, name: &str) -> AppResult<i64> {
        let info = ignore_missing(self.client.inspect_container(name, None).await)?;
        Ok(info.restart_count.unwrap_or(0))
    }

    /// The last `tail` lines the container wrote to stdout and stderr.
    pub async fn container_logs(&self, name: &str, tail: usize) -> AppResult<String> {
        let options = LogsOptions::<String> {
            stdout: true,
            stderr: true,
            tail: tail.to_string(),
            ..Default::default()
        };
        let mut stream = self.client.logs(name, Some(options));
        let mut out = String::new();
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(chunk) => out.push_str(&chunk.to_string()),
                Err(DockerError::DockerResponseServerError {
                    status_code: 404, ..
                }) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(out)
    }

    pub async fn image_exists(&self, image: &str) -> bool {
        self.client.inspect_image(image).await.is_ok()
    }

    pub async fn pull_image(&self, image: &str) -> AppResult<()> {
        let options = CreateImageOptions {
            from_image: image,
            ..Default::default()
        };
        let mut stream = self.client.create_image(Some(options), None, None);
        while let Some(progress) = stream.next().await {
            progress?;
        }
        Ok(())
    }

    /// An immutable reference (`nginx@sha256:...`) for a pulled image, so it can be run again after
    /// its tag has moved on.
    pub async fn image_digest(&self, image: &str) -> Option<String> {
        let info = self.client.inspect_image(image).await.ok()?;
        info.repo_digests?.into_iter().next()
    }

    /// Delete tags of the locally built image `repository` that are not in `keep`.
    pub async fn remove_old_images(&self, repository: &str, keep: &[String]) -> AppResult<()> {
        let options = ListImagesOptions {
            filters: HashMap::from([("reference", vec![repository])]),
            ..Default::default()
        };
        for tag in self
            .client
            .list_images(Some(options))
            .await?
            .into_iter()
            .flat_map(|image| image.repo_tags)
            .filter(|tag| tag.split(':').next() == Some(repository) && !keep.contains(tag))
        {
            let options = None::<RemoveImageOptions>;
            if let Err(e) = self.client.remove_image(&tag, options, None).await {
                tracing::debug!("Keeping image {tag}: {e}");
            }
        }
        Ok(())
    }
}

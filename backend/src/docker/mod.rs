use crate::AppResult;
use bollard::container::{
    Config, CreateContainerOptions, ListContainersOptions, RemoveContainerOptions,
    StartContainerOptions, StopContainerOptions,
};
use bollard::image::CreateImageOptions;
use bollard::Docker;
use futures_util::StreamExt;
use std::collections::HashMap;

pub struct DockerManager {
    client: Docker,
}

impl DockerManager {
    pub async fn new() -> AppResult<Self> {
        let client = Docker::connect_with_local_defaults()
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        client
            .ping()
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        tracing::info!("Docker connected successfully");
        Ok(Self { client })
    }

    pub async fn list_containers(&self, all: bool) -> AppResult<Vec<Container>> {
        let options = ListContainersOptions::<String> {
            all,
            ..Default::default()
        };

        let containers = self
            .client
            .list_containers(Some(options))
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        Ok(containers
            .into_iter()
            .map(|c| Container {
                id: c.id.unwrap_or_default(),
                name: c
                    .names
                    .unwrap_or_default()
                    .first()
                    .cloned()
                    .unwrap_or_default()
                    .trim_start_matches('/')
                    .to_string(),
                status: c.state.unwrap_or_default(),
                image: c.image.unwrap_or_default(),
            })
            .collect())
    }

    pub async fn start_container(&self, id: &str) -> AppResult<()> {
        self.client
            .start_container(id, None::<StartContainerOptions<String>>)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;
        Ok(())
    }

    pub async fn create_and_start_container(
        &self,
        name: &str,
        image: &str,
        host_port: u16,
        container_port: u16,
    ) -> AppResult<String> {
        let mut logs = String::new();
        self.create_and_start_container_with_env(
            name,
            image,
            host_port,
            container_port,
            &[],
            &mut logs,
        )
        .await
    }

    /// Like create_and_start_container but with env vars (KEY=VALUE strings).
    /// Includes pull logs in the provided logs string.
    pub async fn create_and_start_container_with_env(
        &self,
        name: &str,
        image: &str,
        host_port: u16,
        container_port: u16,
        env: &[String],
        logs: &mut String,
    ) -> AppResult<String> {
        self.pull_image(image, logs).await?;

        let _ = self
            .client
            .remove_container(
                name,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await;

        let container_port_str = format!("{}/tcp", container_port);
        let mut exposed_ports = HashMap::new();
        exposed_ports.insert(container_port_str.clone(), HashMap::new());

        let mut port_bindings = HashMap::new();
        port_bindings.insert(
            container_port_str,
            Some(vec![bollard::service::PortBinding {
                host_ip: Some("0.0.0.0".to_string()),
                host_port: Some(host_port.to_string()),
            }]),
        );

        let container_config = Config {
            image: Some(image.to_string()),
            env: Some(env.to_vec()),
            exposed_ports: Some(exposed_ports),
            host_config: Some(bollard::service::HostConfig {
                port_bindings: Some(port_bindings),
                ..Default::default()
            }),
            ..Default::default()
        };

        let options = CreateContainerOptions {
            name: name.to_string(),
            platform: None,
        };

        let response = self
            .client
            .create_container(Some(options), container_config)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        self.client
            .start_container(&response.id, None::<StartContainerOptions<String>>)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        Ok(response.id)
    }

    pub async fn stop_container(&self, id: &str) -> AppResult<()> {
        self.client
            .stop_container(id, Some(StopContainerOptions { t: 10 }))
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;
        Ok(())
    }

    pub async fn remove_container(&self, id: &str) -> AppResult<()> {
        self.client
            .remove_container(
                id,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;
        Ok(())
    }

    pub async fn pull_image(&self, image: &str, logs: &mut String) -> AppResult<()> {
        if self.client.inspect_image(image).await.is_ok() {
            logs.push_str(&format!(
                "[{}] Image {} found locally, skipping pull\n",
                chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
                image
            ));
            return Ok(());
        }

        logs.push_str(&format!(
            "[{}] Pulling image: {}\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
            image
        ));

        let options = CreateImageOptions {
            from_image: image,
            ..Default::default()
        };

        let mut stream = self.client.create_image(Some(options), None, None);

        while let Some(result) = stream.next().await {
            match result {
                Ok(info) => {
                    if let Some(status) = info.status {
                        logs.push_str(&format!(
                            "[{}] Pull: {}\n",
                            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
                            status
                        ));
                    }
                }
                Err(e) => return Err(crate::Error::Docker(e.to_string())),
            }
        }

        Ok(())
    }

    pub async fn deploy(&self, config: &ContainerConfig) -> AppResult<String> {
        let mut logs = String::new();
        self.pull_image(&config.image, &mut logs).await?;

        // Remove existing container with the same name so we can create a new one (redeploy).
        let _ = self
            .client
            .remove_container(
                &config.name,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await;

        let container_port_str = format!("{}/tcp", config.container_port);
        let mut exposed_ports = HashMap::new();
        exposed_ports.insert(container_port_str.clone(), HashMap::new());

        let mut port_bindings = HashMap::new();
        port_bindings.insert(
            container_port_str,
            Some(vec![bollard::service::PortBinding {
                host_ip: Some("0.0.0.0".to_string()),
                host_port: Some(config.host_port.to_string()),
            }]),
        );

        let mut env_vars = config.env.clone();
        if !env_vars.iter().any(|v| v.starts_with("PORT=")) {
            env_vars.push(format!("PORT={}", config.container_port));
        }

        let container_config = Config {
            image: Some(config.image.clone()),
            env: Some(env_vars),
            exposed_ports: Some(exposed_ports),
            host_config: Some(bollard::service::HostConfig {
                port_bindings: Some(port_bindings),
                ..Default::default()
            }),
            ..Default::default()
        };

        let options = CreateContainerOptions {
            name: config.name.clone(),
            platform: None,
        };

        let response = self
            .client
            .create_container(Some(options), container_config)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        self.client
            .start_container(&response.id, None::<StartContainerOptions<String>>)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        Ok(response.id)
    }

    pub async fn create_database_container(
        &self,
        config: &DatabaseConfig,
        logs: &mut String,
    ) -> AppResult<String> {
        logs.push_str(&format!(
            "[{}] Creating database container: {}\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
            config.container_name
        ));

        let container_port = 5432u16; // Default for postgres, mysql also uses 3306
        let container_port_str =
            if config.image.contains("mysql") || config.image.contains("mariadb") {
                "3306/tcp".to_string()
            } else {
                "5432/tcp".to_string()
            };

        let mut exposed_ports = std::collections::HashMap::new();
        exposed_ports.insert(container_port_str.clone(), std::collections::HashMap::new());

        let mut port_bindings = std::collections::HashMap::new();
        port_bindings.insert(
            container_port_str,
            Some(vec![bollard::service::PortBinding {
                host_ip: Some("0.0.0.0".to_string()),
                host_port: Some(config.host_port.to_string()),
            }]),
        );

        // Wait for database to be ready
        let health_check = if config.image.contains("mysql") || config.image.contains("mariadb") {
            "mysqladmin ping -h localhost"
        } else {
            "pg_isready -U postgres"
        };

        let container_config = Config {
            image: Some(config.image.clone()),
            env: Some(config.env.clone()),
            exposed_ports: Some(exposed_ports),
            host_config: Some(bollard::service::HostConfig {
                port_bindings: Some(port_bindings),
                ..Default::default()
            }),
            cmd: Some(vec![
                "/bin/sh".to_string(),
                "-c".to_string(),
                format!("{}; exec docker-entrypoint.sh postgres", health_check),
            ]),
            ..Default::default()
        };

        // Remove existing container if any
        let _ = self
            .client
            .remove_container(
                &config.container_name,
                Some(RemoveContainerOptions {
                    force: true,
                    ..Default::default()
                }),
            )
            .await;

        let options = CreateContainerOptions {
            name: config.container_name.clone(),
            platform: None,
        };

        logs.push_str(&format!(
            "[{}] Starting database container with image: {}\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S"),
            config.image
        ));

        let response = self
            .client
            .create_container(Some(options), container_config)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        self.client
            .start_container(&response.id, None::<StartContainerOptions<String>>)
            .await
            .map_err(|e| crate::Error::Docker(e.to_string()))?;

        // Wait for database to be ready
        logs.push_str(&format!(
            "[{}] Waiting for database to be ready...\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S")
        ));

        tokio::time::sleep(tokio::time::Duration::from_secs(10)).await;

        logs.push_str(&format!(
            "[{}] Database container created successfully\n",
            chrono::Utc::now().format("%Y-%m-%d %H:%M:%S")
        ));

        Ok(response.id)
    }
}

#[derive(Debug, Clone)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub status: String,
    pub image: String,
}

#[derive(Debug, Clone)]
pub struct ContainerConfig {
    pub name: String,
    pub image: String,
    pub host_port: u16,
    pub container_port: u16,
    pub env: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub container_name: String,
    pub image: String,
    pub host_port: u16,
    pub db_name: String,
    pub user: String,
    pub password: String,
    pub env: Vec<String>,
}

impl DatabaseConfig {
    pub fn new(preset_id: &str, app_id: &str, app_name: &str, host_port: u16) -> Self {
        let password = generate_random_password(16);
        let user = format!(
            "{}_{}",
            app_name.replace('-', "_").replace(' ', "_"),
            &password[..8]
        );
        let db_name = app_name.replace('-', "_").replace(' ', "_").to_lowercase();

        let (image, env) = match preset_id {
            "mysql" => (
                "mysql:8".to_string(),
                vec![
                    format!("MYSQL_ROOT_PASSWORD={}", &password),
                    format!("MYSQL_DATABASE={}", db_name),
                    format!("MYSQL_USER={}", user),
                    format!("MYSQL_PASSWORD={}", password),
                ],
            ),
            "mariadb" => (
                "mariadb:11".to_string(),
                vec![
                    format!("MARIADB_ROOT_PASSWORD={}", &password),
                    format!("MARIADB_DATABASE={}", db_name),
                    format!("MARIADB_USER={}", user),
                    format!("MARIADB_PASSWORD={}", password),
                ],
            ),
            "postgres" | _ => (
                "postgres:16-alpine".to_string(),
                vec![
                    format!("POSTGRES_PASSWORD={}", &password),
                    format!("POSTGRES_DB={}", db_name),
                    format!("POSTGRES_USER={}", user),
                ],
            ),
        };

        Self {
            container_name: format!("lightpup-db-{}", app_id),
            image,
            host_port,
            db_name,
            user,
            password,
            env,
        }
    }
}

fn generate_random_password(length: usize) -> String {
    use rand::Rng;
    const CHARSET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut rng = rand::rngs::OsRng;
    let mut result = String::with_capacity(length);
    for _ in 0..length {
        result.push(CHARSET[rng.gen_range(0..CHARSET.len())] as char);
    }
    result
}

pub mod api;
pub mod config;
pub mod db;
pub mod docker;
pub mod proxy;
pub mod tls;

pub use anyhow::Result;
pub use thiserror::Error;

use std::sync::Arc;

use axum::{routing::get, Router};
use tower_http::services::ServeDir;

pub use config::Config;
pub use db::Database;
pub use docker::DockerManager;
pub use tls::TlsManager;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub db: Arc<Database>,
    pub docker: Arc<Option<DockerManager>>,
    pub tls: Arc<TlsManager>,
}

impl AppState {
    /// Open the data directory and connect to Docker (optional: the UI works without it).
    pub async fn init(config: Config) -> anyhow::Result<Self> {
        let docker = match DockerManager::new().await {
            Ok(d) => Some(d),
            Err(e) => {
                tracing::warn!("Docker not available: {}", e);
                None
            }
        };
        Self::with_docker(config, docker).await
    }

    pub async fn with_docker(
        config: Config,
        docker: Option<DockerManager>,
    ) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&config.data_dir)?;
        let db = Database::connect(&config.data_dir.join("lightpup.db")).await?;
        Ok(Self {
            tls: Arc::new(TlsManager::new(config.data_dir.clone())),
            db: Arc::new(db),
            docker: Arc::new(docker),
            config: Arc::new(config),
        })
    }
}

/// The complete HTTP application: API, dashboard assets, and the reverse proxy as fallback.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(|| async { "OK" }))
        .merge(api::routes(state.clone()))
        .nest_service("/ui", ServeDir::new(&state.config.ui_dir))
        .fallback(proxy::proxy_request)
        .with_state(state)
}

#[derive(Error, Debug)]
pub enum Error {
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),

    #[error("Docker error: {0}")]
    Docker(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Not found: {0}")]
    NotFound(String),

    #[error("Already exists: {0}")]
    AlreadyExists(String),

    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Internal: {0}")]
    Internal(String),
}

impl serde::Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = std::result::Result<T, Error>;

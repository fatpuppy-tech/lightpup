pub mod api;
pub mod backup;
pub mod config;
pub mod cron;
pub mod db;
pub mod deploy;
pub mod docker;
pub mod proxy;
pub mod ssh;
pub mod tls;

pub use anyhow::Result;
pub use thiserror::Error;

use std::sync::Arc;

use axum::{
    http::StatusCode,
    middleware,
    response::{IntoResponse, Redirect, Response},
    routing::get,
    Json, Router,
};
use tower_http::services::{ServeDir, ServeFile};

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
    pub deploy_locks: Arc<deploy::Locks>,
    pub attempts: Arc<api::attempts::Attempts>,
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
            tls: Arc::new(TlsManager::new(&config)?),
            db: Arc::new(db),
            docker: Arc::new(docker),
            deploy_locks: Arc::default(),
            attempts: Arc::default(),
            config: Arc::new(config),
        })
    }

    pub fn docker(&self) -> AppResult<&DockerManager> {
        self.docker
            .as_ref()
            .as_ref()
            .ok_or_else(|| Error::Unavailable("Docker is not available on this server".into()))
    }
}

/// The complete HTTP application. Requests for the domain of a deployed app go to that app, whatever
/// their path; everything else is the dashboard and its API.
pub fn router(state: AppState) -> Router {
    // Client-side routes such as /ui/projects/1 are all served by index.html.
    let ui = ServeDir::new(&state.config.ui_dir)
        .fallback(ServeFile::new(state.config.ui_dir.join("index.html")));
    Router::new()
        .route("/health", get(|| async { "OK" }))
        .route("/", get(|| async { Redirect::to("/ui/") }))
        .merge(api::routes(state.clone()))
        .nest_service("/ui", ui)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            proxy::route_by_host,
        ))
        .with_state(state)
}

/// The one error type of the crate. Handlers return it directly; see `IntoResponse` below for how
/// it reaches the client.
#[derive(Error, Debug)]
pub enum Error {
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("Docker error: {0}")]
    Docker(#[from] bollard::errors::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Internal(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    AlreadyExists(String),
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    TooManyRequests(String),
    #[error("{0}")]
    Unavailable(String),
    /// Something the user asked for was tried and failed; the message explains why.
    #[error("{0}")]
    Failed(String),
}

pub type AppResult<T> = std::result::Result<T, Error>;

impl IntoResponse for Error {
    /// `{ "error": "..." }`. Details of unexpected errors are logged, not sent.
    fn into_response(self) -> Response {
        let status = match self {
            Error::NotFound(_) => StatusCode::NOT_FOUND,
            Error::AlreadyExists(_) => StatusCode::CONFLICT,
            Error::InvalidInput(_) => StatusCode::BAD_REQUEST,
            Error::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Error::Forbidden(_) => StatusCode::FORBIDDEN,
            Error::TooManyRequests(_) => StatusCode::TOO_MANY_REQUESTS,
            Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Error::Failed(_) => StatusCode::INTERNAL_SERVER_ERROR,
            Error::Database(_) | Error::Docker(_) | Error::Io(_) | Error::Internal(_) => {
                tracing::error!("{self}");
                let body = serde_json::json!({ "error": "An internal error occurred" });
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response();
            }
        };
        (
            status,
            Json(serde_json::json!({ "error": self.to_string() })),
        )
            .into_response()
    }
}

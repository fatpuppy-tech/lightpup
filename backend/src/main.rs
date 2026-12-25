use lightpup::{config::Config, cron, router, AppState};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(tracing_subscriber::fmt::layer())
        .init();

    tracing::info!("Starting LightPup v{}", env!("CARGO_PKG_VERSION"));

    let config = Config::from_env()?;
    let listen = config.listen;
    tracing::info!("Data directory: {}", config.data_dir.display());

    let state = AppState::init(config).await?;
    let interrupted = state.db.fail_interrupted_deployments().await?;
    if interrupted > 0 {
        tracing::warn!("Marked {interrupted} interrupted deployment(s) as failed");
    }
    tokio::spawn(cron::run(state.clone()));

    let listener = tokio::net::TcpListener::bind(listen).await?;
    tracing::info!("HTTP server listening on {}", listen);
    let app = router(state).into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    Ok(())
}

async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};

    let mut term = signal(SignalKind::terminate()).unwrap();
    let mut int = signal(SignalKind::interrupt()).unwrap();

    tokio::select! {
        _ = term.recv() => tracing::info!("Received SIGTERM"),
        _ = int.recv() => tracing::info!("Received SIGINT"),
    }

    tracing::info!("Shutting down...");
}

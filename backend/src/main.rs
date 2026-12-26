use lightpup::{backup, config::Config, cron, router, tls, AppState};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("LightPup {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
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
    state.db.fail_interrupted_previews().await?;
    backup::recover(&state).await?;
    tokio::spawn(cron::run(state.clone()));
    tokio::spawn(backup::keep_own_database(state.clone()));

    let https = axum_server::Handle::new();
    if let Some(address) = state.config.https_listen {
        let listener = std::net::TcpListener::bind(address)
            .map_err(|e| anyhow::anyhow!("Cannot listen on {address} for HTTPS: {e}"))?;
        tracing::info!("HTTPS server listening on {address}");
        let server = tls::serve(state.clone(), listener, https.clone());
        tokio::spawn(async move {
            if let Err(e) = server.await {
                tracing::error!("HTTPS server stopped: {e}");
            }
        });
        tokio::spawn(tls::keep_certificates(state.clone()));
    }

    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .map_err(|e| anyhow::anyhow!("Cannot listen on {listen}: {e}"))?;
    tracing::info!("HTTP server listening on {}", listen);
    let app = router(state).into_make_service_with_connect_info::<std::net::SocketAddr>();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            https.graceful_shutdown(Some(std::time::Duration::from_secs(10)));
        })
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

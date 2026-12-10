use std::sync::Arc;

use kinora_server::{AppState, Config, MIGRATOR, app, mail::LogMailer, sessions::Hub};
use sqlx::postgres::PgPoolOptions;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info,sqlx=warn".into()))
        .init();
    let cfg = Config::from_env().unwrap_or_else(|e| {
        eprintln!("kinora-server: {e}");
        std::process::exit(2);
    });
    let db = PgPoolOptions::new().max_connections(20).connect(&cfg.database_url).await.expect("connect to Postgres");
    MIGRATOR.run(&db).await.expect("migrate");
    let state = AppState {
        db,
        mailer: Arc::new(LogMailer { show: cfg.log_codes }),
        hub: Arc::new(Hub::default()),
        live: Default::default(),
        cfg: Arc::new(cfg.clone()),
    };
    let listener = tokio::net::TcpListener::bind(cfg.bind).await.expect("bind");
    tracing::info!(addr = %cfg.bind, "kinora-server listening");
    axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .expect("serve");
}

//! Kinora's backend: accounts (email codes), library sync, the shared analysis cache and live
//! sessions, and the social layer (profiles, follows, messages: docs/social.md), over one Postgres. See README.md for the API.

pub mod analysis;
pub mod auth;
pub mod config;
pub mod error;
pub mod library;
pub mod live;
pub mod mail;
pub mod messages;
pub mod ota;
pub mod sessions;
pub mod social;
pub mod timing;

use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::get};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower_http::{cors::CorsLayer, limit::RequestBodyLimitLayer, trace::TraceLayer};

pub use config::Config;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub cfg: Arc<Config>,
    pub mailer: Arc<dyn mail::Mailer>,
    pub hub: Arc<sessions::Hub>,
    /// The per-user sockets of the social layer, and its rate limits.
    pub live: Arc<live::Live>,
}

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .merge(auth::routes())
        .merge(library::routes())
        .merge(analysis::routes())
        .merge(sessions::routes())
        .merge(social::routes())
        .merge(messages::routes())
        .merge(live::routes())
        .layer(RequestBodyLimitLayer::new(1024 * 1024))
        // After the limit above: app updates upload files larger than that (their own limits, see ota.rs).
        .merge(ota::routes())
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        // Outermost: times everything below it (see timing.rs).
        .layer(axum::middleware::from_fn(timing::timing))
        .with_state(state)
}

async fn health(State(s): State<AppState>) -> Json<Value> {
    let db = sqlx::query_scalar::<_, i32>("select 1").fetch_one(&s.db).await.is_ok();
    Json(json!({ "ok": db, "db": db, "live": sessions::live_rooms(&s.hub) }))
}

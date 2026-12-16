//! Library root: re-exports the pieces the integration tests drive.
#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod models;
pub mod queryutil;
pub mod ratelimit;
pub mod server;
pub mod static_assets;
pub mod validate;

pub mod seed;
mod slug;

use std::sync::Arc;

use config::Config;
use db::Database;
use server::HttpServer;

/// Validates configuration, opens the database, seeds it when asked and
/// runs the HTTP server until SIGTERM/SIGINT.
pub fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    log::info!(
        "starting realworld: listen={} db={} workers={} token_ttl={}s seed={} rate_limit/min={}",
        config.listen_addr,
        config.database_path,
        config.worker_threads,
        config.token_ttl_seconds,
        config.seed,
        config.rate_limit_per_minute
    );

    let database = Arc::new(
        Database::open_with_pool(&config.database_path, config.read_pool_size)
            .map_err(|e| format!("{}", e))?,
    );
    let writer = database.writer().map_err(|e| format!("{e}"))?;
    db::migrate(&writer).map_err(|e| format!("{e}"))?;
    drop(writer);
    if config.seed {
        seed::seed_if_empty(&database).map_err(|e| format!("{e}"))?;
    }

    let state = Arc::new(api::AppState {
        config: Arc::new(config.clone()),
        db: database,
        limiter: Arc::new(ratelimit::RateLimiter::new(config.clone())),
    });

    let server = HttpServer::new(state, config).map_err(|e| format!("{e}"))?;
    server.run().map_err(|e| format!("{e}"))
}

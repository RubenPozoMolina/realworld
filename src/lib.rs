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

/// One-shot health probe for the container `HEALTHCHECK` (which must run
/// without a shell): performs `GET /api/health` against the locally running
/// server and returns Ok(()) on a 200 response.
pub fn healthcheck_probe() -> Result<(), String> {
    let config = config::Config::from_env()?;
    let addr = config.listen_addr;
    let host = if addr.ip().is_unspecified() {
        "127.0.0.1"
    } else {
        &addr.ip().to_string()
    };
    let target = format!("{host}:{}", addr.port());
    let probe = || -> Result<(), String> {
        let mut stream =
            std::net::TcpStream::connect(target).map_err(|e| format!("connect failed: {e}"))?;
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .map_err(|e| format!("set_read_timeout: {e}"))?;
        use std::io::{BufRead, BufReader, Write};
        // The request must end with the exact "\r\n\r\n" header terminator:
        // writeln! would append an extra "\n" (making "\r\n\n"), which a
        // strict HTTP parser treats as an incomplete header block.
        stream
            .write_all(
                format!("GET /api/health HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .map_err(|e| format!("write request: {e}"))?;
        stream.flush().map_err(|e| format!("flush request: {e}"))?;
        let mut reader = BufReader::new(&stream);
        let mut status_line = String::new();
        reader
            .read_line(&mut status_line)
            .map_err(|e| format!("read status: {e}"))?;
        if status_line.starts_with("HTTP/1.1 200") || status_line.starts_with("HTTP/1.0 200") {
            Ok(())
        } else {
            Err(format!("unexpected status: {}", status_line.trim()))
        }
    };
    probe()
}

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

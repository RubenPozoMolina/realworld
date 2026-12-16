//! Process bootstrap: logging, panic hook, configuration, seed, server.
#![forbid(unsafe_code)]

use std::process::ExitCode;

/// Entry point. All diagnostics go through the `log` facade, never `println!`.
fn main() -> ExitCode {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or(env_or("RUST_LOG", "info")),
    )
    .format_timestamp_millis()
    .init();

    // A panic in any worker thread must not kill the process silently; log and keep serving.
    std::panic::set_hook(Box::new(|info| {
        log::error!("panic captured: {info}");
    }));

    match realworld::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("fatal: {error}");
            ExitCode::FAILURE
        }
    }
}

fn env_or(key: &str, fallback: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| fallback.to_string())
}

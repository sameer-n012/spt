use chrono::Local;
use dotenvy::dotenv;
use fern::Dispatch;
use log::{error, info, LevelFilter};
use spt::server;
use std::env;

#[tokio::main]
async fn main() {
    // Load environment variables from .env file
    dotenv().ok();

    // Initialize logging (logs/ may not exist next to a release binary)
    if let Err(e) = std::fs::create_dir_all("logs") {
        eprintln!("Failed to create logs directory: {}", e);
    }
    let log_file_name = format!(
        "logs/spt_server_{}.log",
        Local::now().format("%Y%m%d-%H%M%S")
    );
    let logger = Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "{} [{}] {}: {}",
                Local::now().format("%Y-%m-%d %H:%M:%S%.6f"),
                record.level(),
                record.target(),
                message
            ))
        })
        .level(LevelFilter::Warn)
        .level_for("spt", LevelFilter::Debug)
        .chain(std::io::stdout())
        .chain(fern::log_file(log_file_name).unwrap())
        .apply();

    if logger.is_err() {
        eprintln!("Failed to initialize logger: {:?}", logger.err());
    }

    info!("Starting server.");

    // Read port and client timeout from environment or use defaults
    // the server itself never times out, SPT_SERVER_TIMEOUT_SECONDS only expires client_ids
    let port: u16 = env::var("SPT_SERVER_PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8080);
    let client_timeout_secs: u64 = env::var("SPT_SERVER_TIMEOUT_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);

    if let Err(e) =
        server::web::server::start_server(port, std::time::Duration::from_secs(client_timeout_secs))
            .await
    {
        error!("Server error: {}", e);
    }

    info!("Stopping server.");
}

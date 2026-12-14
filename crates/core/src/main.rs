use daly_config::ConfigStore;
use daly_core::DalyCore;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let mut args = std::env::args().skip(1);
    let mut config_path: Option<PathBuf> = None;
    let mut socket_path: Option<PathBuf> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                if let Some(p) = args.next() {
                    config_path = Some(PathBuf::from(p));
                }
            }
            "--socket" => {
                if let Some(p) = args.next() {
                    socket_path = Some(PathBuf::from(p));
                }
            }
            _ => {}
        }
    }

    let store = match config_path {
        Some(p) => ConfigStore::with_path(p),
        None => ConfigStore::new()?,
    };

    let core = DalyCore::new(store, socket_path)?;
    core.run_server().await
}

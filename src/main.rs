use tracing_subscriber::EnvFilter;
use wordbytes::{config::Config, run};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf));
    let config = match Config::from_args_and_env_for_exe(
        std::env::args().collect(),
        |key| std::env::var(key).ok(),
        exe_dir.as_deref(),
    ) {
        Ok(config) => config,
        Err(error) => {
            // clap prints help and version itself; without this handling,
            // anyhow would turn it into an "Error:" with exit code 1.
            if let Some(clap_error) = error.downcast_ref::<clap::Error>() {
                if matches!(
                    clap_error.kind(),
                    clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
                ) {
                    clap_error.exit();
                }
            }
            return Err(error);
        }
    };

    run(config).await
}

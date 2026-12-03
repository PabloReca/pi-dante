use std::path::PathBuf;

use clap::Parser;

#[derive(Parser, Debug)]
#[clap(author, version, about, long_about = None)]
struct Args {
    /// Configuration file to use
    #[clap(
        long = "config",
        short = 'c',
        default_value = "/etc/statime/statime.toml"
    )]
    config_file: PathBuf,
}

#[tokio::main]
async fn main() {
    let args = Args::parse();
    let config = statime_linux::initialize_logging_parse_config(&args.config_file);
    statime_linux::daemon::run_daemon(config).await;
}

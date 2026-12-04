//! wism command line.

mod adapters;
mod catalog_args;
mod detect;
mod gateway_args;
mod probe;
mod run;
mod sampling_args;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about = "WOLF ISM7 / WOLF Link bridge")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Connect once, show gateway and bus devices, read selected values, close cleanly.
    Probe(probe::ProbeArgs),
    /// Connect once, detect the installation and show what would be served; never writes.
    Detect(detect::DetectArgs),
    /// Run the bridge: gateway to MQTT with Home Assistant discovery.
    Run(Box<run::RunArgs>),
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    match Cli::parse().command {
        Command::Probe(args) => probe::run(args).await,
        Command::Detect(args) => detect::run(args).await,
        Command::Run(args) => run::run(*args).await,
    }
}

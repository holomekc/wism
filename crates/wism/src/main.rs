//! wism command line.

mod probe;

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
    }
}

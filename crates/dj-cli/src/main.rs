//! The `dj` binary.
//!
//! Subcommands are wired up milestone by milestone; a subcommand whose milestone has not landed
//! exits with status 2 and says which milestone delivers it.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod analyze;
mod config_cmd;
mod ffi;
mod library;
mod paths;
mod play;
mod render;
mod report;
mod soak;

/// Automatic DJ engine.
#[derive(Debug, Parser)]
#[command(name = "dj", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Analyze every audio file under a directory into the library.
    Analyze(analyze::AnalyzeArgs),
    /// Background analysis worker process; spawned by `dj analyze`.
    #[command(hide = true)]
    AnalyzeWorker(analyze::WorkerArgs),
    /// Render a timeline, or an automatic set through a folder, to a WAV file.
    Render(render::RenderArgs),
    /// Play a live set on the output device, steered with stdin commands.
    Play(play::PlayArgs),
    /// Serve the HTTP/WebSocket API (M5).
    Serve,
    /// Drive randomized commands against the live session on a virtual clock for hours.
    Soak(soak::SoakArgs),
    /// Inspect and check configuration.
    #[command(subcommand)]
    Config(config_cmd::ConfigCommand),
}

fn main() -> ExitCode {
    init_tracing();
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Analyze(args) => analyze::run(args),
        Command::AnalyzeWorker(args) => analyze::run_worker(args),
        Command::Render(args) => render::run(args),
        Command::Soak(args) => soak::run(args),
        Command::Play(args) => play::run(args),
        Command::Serve => not_yet("M5"),
        Command::Config(cmd) => config_cmd::run(cmd),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            tracing::error!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

fn not_yet(milestone: &str) -> anyhow::Result<ExitCode> {
    tracing::error!("this subcommand lands in milestone {milestone}");
    Ok(ExitCode::from(2))
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("DJ_LOG").unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,symphonia=warn,symphonia_bundle_mp3=warn")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

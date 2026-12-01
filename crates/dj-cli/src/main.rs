//! The `dj` binary.
//!
//! `analyze`, `render`, `audit`, `play`, `serve`, `soak` and `config`; `analyze-worker` is the hidden
//! child process `analyze` spawns.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod analyze;
mod audit;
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
    /// Plan a set through a folder, render it, and measure every transition.
    Audit(audit::AuditArgs),
    /// Play a live set on the output device, steered with stdin commands.
    Play(play::PlayArgs),
    /// Play a live set steered through the HTTP and WebSocket API.
    Serve(play::ServeArgs),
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
        Command::Audit(args) => audit::run(args),
        Command::Soak(args) => soak::run(args),
        Command::Play(args) => play::run(args),
        Command::Serve(args) => play::serve(args),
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

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("DJ_LOG").unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new("info,symphonia=warn,symphonia_bundle_mp3=warn")
    });
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

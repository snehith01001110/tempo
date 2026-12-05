//! The `dj` binary.
//!
//! `analyze`, `render`, `audit`, `play`, `serve`, `soak`, `config` and `licenses`; `analyze-worker` is the hidden
//! child process `analyze` spawns.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

mod analyze;
mod audit;
mod audition;
mod bench;
mod config_cmd;
mod feedback;
mod ffi;
mod jobs;
mod library;
mod licence;
mod mashup;
mod measure;
mod paths;
mod play;
mod pool;
mod render;
mod replay;
mod report;
mod report_feedback;
#[cfg(feature = "research-models")]
mod separate;
mod soak;
mod stems;
mod stored;

/// Freed songs go back to the system at once (PF-04, ADR 0049).
#[global_allocator]
static ALLOCATOR: ffi::alloc::DjAllocator = ffi::alloc::DjAllocator;

/// The git commit this binary was built from (`-dirty` with local changes), from `build.rs`.
pub(crate) const BUILD_COMMIT: &str = env!("DJ_BUILD_COMMIT");

/// What `dj --version` prints: the crate version, the commit, and the planner version
/// (`dj_planner::PLANNER_VERSION`; a test keeps the two equal).
const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (commit ",
    env!("DJ_BUILD_COMMIT"),
    ", planner 15)"
);

/// Automatic DJ engine.
#[derive(Debug, Parser)]
#[command(name = "dj", version = VERSION, about)]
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
    /// Turn transition records, ratings and signals into numbers (ADR 0027).
    Feedback(feedback::FeedbackArgs),
    /// Play a live set on the output device, steered with stdin commands.
    Play(play::PlayArgs),
    /// Play a live set steered through the HTTP and WebSocket API.
    Serve(play::ServeArgs),
    /// Drive randomized commands against the live session on a virtual clock for hours.
    Soak(soak::SoakArgs),
    /// Measure performance against the M10 budgets (PF-01) on a set made by `scripts/perf-set`.
    Bench(bench::BenchArgs),
    /// Split files into stems with the research-only htdemucs (personal build only, ADR 0024).
    #[cfg(feature = "research-models")]
    Separate(separate::SeparateArgs),
    /// Inspect and check configuration.
    #[command(subcommand)]
    Config(config_cmd::ConfigCommand),
    /// Print the third-party notices: every component this binary contains and its licence.
    Licenses,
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
        Command::Bench(args) => bench::run(args),
        #[cfg(feature = "research-models")]
        Command::Separate(args) => separate::run(args),
        Command::Play(args) => play::run(args),
        Command::Serve(args) => play::serve(args),
        Command::Config(cmd) => config_cmd::run(cmd),
        Command::Feedback(args) => feedback::run(args),
        Command::Licenses => print_licenses(),
    };
    match result {
        Ok(code) => code,
        Err(err) => {
            tracing::error!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::print_stdout)] // the notices are the command's output
fn print_licenses() -> anyhow::Result<ExitCode> {
    print!("{}", dj_server::notices::THIRD_PARTY_NOTICES);
    Ok(ExitCode::SUCCESS)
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_names_the_planner_version() {
        let planner = format!("planner {})", dj_planner::PLANNER_VERSION);
        assert!(super::VERSION.ends_with(&planner), "{}", super::VERSION);
    }
}

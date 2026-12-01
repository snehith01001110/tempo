//! `dj config …`: inspect and check configuration.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::Subcommand;
use dj_core::config::Config;

/// Configuration subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum ConfigCommand {
    /// Print the default configuration as TOML.
    Defaults,
    /// Validate a configuration file and print its analysis fingerprint.
    Check {
        /// Path to a TOML configuration file.
        path: PathBuf,
    },
}

/// Runs a configuration subcommand.
#[allow(clippy::print_stdout)] // printing is the point of this subcommand
pub(crate) fn run(cmd: ConfigCommand) -> anyhow::Result<ExitCode> {
    match cmd {
        ConfigCommand::Defaults => {
            print!("{}", Config::default().to_toml_string()?);
        }
        ConfigCommand::Check { path } => {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let config = Config::from_toml_str(&text)
                .with_context(|| format!("checking {}", path.display()))?;
            println!("ok");
            println!("analysis fingerprint: {}", config.analysis.fingerprint()?);
        }
    }
    Ok(ExitCode::SUCCESS)
}

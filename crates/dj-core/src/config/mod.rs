//! Versioned configuration with documented defaults.
//!
//! Every musical threshold lives here; no other crate hard-codes one. The configuration is split
//! by consumer, because the split decides what invalidates the analysis cache:
//!
//! - [`AnalysisConfig`] parameters change analysis results. Its [`AnalysisConfig::fingerprint`]
//!   is part of the analysis cache key, so changing any of them re-analyzes the library.
//! - [`PlannerConfig`] and [`EngineConfig`] never affect analysis. Changing them must not (and
//!   cannot) trigger re-analysis.
//!
//! Every field has a default, so a configuration file only needs the values it overrides.
//! Unknown keys are rejected so that a typo cannot silently fall back to a default.
//! `schemas/config.schema.json` and `config/defaults.toml` are generated from these types and
//! checked in; a test fails if they drift.

mod analysis;
mod engine;
mod feedback;
mod library;
mod planner;
mod visuals;

pub use analysis::*;
pub use engine::*;
pub use feedback::*;
pub use library::*;
pub use planner::*;
pub use visuals::*;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Version of the configuration file format. Bump it when a field is renamed, removed or changes
/// meaning; adding a field with a default does not require a bump.
pub const CONFIG_VERSION: u32 = 1;

/// The complete configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Configuration format version. Must equal [`CONFIG_VERSION`].
    pub config_version: u32,
    /// Analysis parameters. Part of the analysis cache key.
    pub analysis: AnalysisConfig,
    /// Set-planning parameters: selection, transitions, requests, skip.
    pub planner: PlannerConfig,
    /// Audio engine parameters: rendering, gain staging, fail-safes.
    pub engine: EngineConfig,
    /// Library and analysis-worker parameters.
    pub library: LibraryConfig,
    /// Rating transitions.
    pub feedback: FeedbackConfig,
    /// Waveforms and artwork for screens.
    pub visuals: VisualsConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            analysis: AnalysisConfig::default(),
            planner: PlannerConfig::default(),
            engine: EngineConfig::default(),
            library: LibraryConfig::default(),
            feedback: FeedbackConfig::default(),
            visuals: VisualsConfig::default(),
        }
    }
}

/// A configuration that could not be loaded or failed validation.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The TOML text did not parse or did not match the schema.
    #[error("configuration does not parse: {0}")]
    Parse(#[from] toml::de::Error),
    /// The file declares a format version this build does not understand.
    #[error("configuration version {found} is not supported (expected {CONFIG_VERSION})")]
    UnsupportedVersion {
        /// The version found in the file.
        found: u32,
    },
    /// A value is outside its valid range or contradicts another value.
    #[error("invalid configuration value `{field}`: {reason}")]
    Invalid {
        /// Dotted path of the offending field, e.g. `planner.tempo.sync_freely_max`.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },
}

impl Config {
    /// Parses a TOML document, applies defaults for missing keys and validates the result.
    pub fn from_toml_str(text: &str) -> Result<Self, ConfigError> {
        let config: Config = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    /// Serializes the configuration as TOML.
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    /// Checks ranges and cross-field invariants.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.config_version != CONFIG_VERSION {
            return Err(ConfigError::UnsupportedVersion {
                found: self.config_version,
            });
        }
        self.analysis.validate()?;
        self.planner.validate()?;
        self.engine.validate()?;
        self.library.validate()?;
        self.feedback.validate()?;
        self.visuals.validate()?;
        check::ensure(
            self.analysis.mix_map.band_low_mid_hz == self.engine.eq.low_mid_hz
                && self.analysis.mix_map.band_mid_high_hz == self.engine.eq.mid_high_hz,
            "analysis.mix_map.band_low_mid_hz",
            "the band crossovers must equal engine.eq.low_mid_hz and engine.eq.mid_high_hz",
        )?;
        Ok(())
    }
}

/// Helpers shared by the section validators.
pub(crate) mod check {
    use super::ConfigError;

    /// Fails with `reason` unless `ok`.
    pub(crate) fn ensure(ok: bool, field: &'static str, reason: &str) -> Result<(), ConfigError> {
        if ok {
            Ok(())
        } else {
            Err(ConfigError::Invalid {
                field,
                reason: reason.to_owned(),
            })
        }
    }

    /// Fails unless `value` is finite and inside `[lo, hi]`.
    pub(crate) fn in_range(
        value: f64,
        lo: f64,
        hi: f64,
        field: &'static str,
    ) -> Result<(), ConfigError> {
        ensure(
            value.is_finite() && value >= lo && value <= hi,
            field,
            &format!("must be within [{lo}, {hi}], got {value}"),
        )
    }
}

#[cfg(test)]
mod tests;

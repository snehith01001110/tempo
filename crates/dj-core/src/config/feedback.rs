//! Rating transitions (ADR 0027). Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};

/// When a transition can be rated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FeedbackConfig {
    /// How long after a transition ends it can still be rated, in seconds. Ratings are given
    /// live, while the transition is fresh (owner's decision D1).
    pub window_s: f64,
    /// How many of the latest finished transitions can be rated (besides the running one).
    pub rateable: u32,
}

impl Default for FeedbackConfig {
    fn default() -> Self {
        Self {
            window_s: 180.0,
            rateable: 2,
        }
    }
}

impl FeedbackConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        in_range(self.window_s, 10.0, 3600.0, "feedback.window_s")?;
        ensure(
            (1..=20).contains(&self.rateable),
            "feedback.rateable",
            "must be within [1, 20]",
        )
    }
}

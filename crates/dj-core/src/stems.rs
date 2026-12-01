//! Stem-aware data model (interfaces only until M6).
//!
//! No stem separator ships yet: the commercial status of the usable pretrained weights is
//! unresolved (see ADR 0002). Transitions must work with EQ and filters alone; stem lanes are
//! optional everywhere and the engine ignores them until M6.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A separated source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Stem {
    /// Drums and percussion.
    Drums,
    /// Bass.
    Bass,
    /// Lead and backing vocals.
    Vocals,
    /// Everything else (harmony, leads, effects).
    Other,
}

impl Stem {
    /// All stems in a fixed order.
    pub const ALL: [Stem; 4] = [Stem::Drums, Stem::Bass, Stem::Vocals, Stem::Other];
}

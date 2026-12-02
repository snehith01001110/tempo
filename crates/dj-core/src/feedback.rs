//! What a rating of a transition says (ADR 0027): a verdict and optional reasons.
//!
//! The reasons are a fixed list so that ratings can be counted and tied to measurements. They
//! change only with a note in the acceptance record (`docs/acceptance/m9.md`): old ratings must
//! stay readable.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Thumbs up or down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Good.
    Up,
    /// Bad.
    Down,
}

/// Why a transition was good or bad. Each belongs to one verdict ([`Reason::verdict`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Down: it changed too suddenly.
    TooAbrupt,
    /// Down: it went on too long.
    TooLong,
    /// Down: the level dropped (a hole).
    LevelDipped,
    /// Down: the level jumped up.
    LevelJumped,
    /// Down: the beats did not line up.
    OffBeat,
    /// Down: the keys clashed.
    KeysClash,
    /// Down: two vocals sang over each other.
    VocalsClash,
    /// Down: the two bass lines muddied each other.
    BassMuddy,
    /// Down: the moment to leave or enter was wrong.
    WrongMoment,
    /// Down: it cut off a good part of a song.
    CutGoodPart,
    /// Down: the next song was the wrong choice.
    WrongSong,
    /// Down: too simple for the moment.
    TooPlain,
    /// Down: too much going on.
    TooBusy,
    /// Up: smooth.
    Smooth,
    /// Up: a great moment to mix.
    GreatMoment,
    /// Up: a great choice of song.
    GreatSong,
    /// Up: creative.
    Creative,
    /// Up: it kept the energy.
    KeptEnergy,
}

impl Reason {
    /// Every reason, down reasons first, in their default order.
    pub const ALL: [Reason; 18] = [
        Reason::TooAbrupt,
        Reason::TooLong,
        Reason::LevelDipped,
        Reason::LevelJumped,
        Reason::OffBeat,
        Reason::KeysClash,
        Reason::VocalsClash,
        Reason::BassMuddy,
        Reason::WrongMoment,
        Reason::CutGoodPart,
        Reason::WrongSong,
        Reason::TooPlain,
        Reason::TooBusy,
        Reason::Smooth,
        Reason::GreatMoment,
        Reason::GreatSong,
        Reason::Creative,
        Reason::KeptEnergy,
    ];

    /// The verdict this reason explains.
    pub fn verdict(self) -> Verdict {
        match self {
            Reason::Smooth
            | Reason::GreatMoment
            | Reason::GreatSong
            | Reason::Creative
            | Reason::KeptEnergy => Verdict::Up,
            _ => Verdict::Down,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_is_listed_once_with_its_verdict() {
        let downs = Reason::ALL
            .iter()
            .filter(|r| r.verdict() == Verdict::Down)
            .count();
        assert_eq!(downs, 13);
        assert_eq!(Reason::ALL.len() - downs, 5);
        let mut seen = std::collections::HashSet::new();
        assert!(Reason::ALL.iter().all(|r| seen.insert(*r)));
        assert_eq!(
            serde_json::to_string(&Reason::LevelDipped).unwrap_or_default(),
            "\"level_dipped\""
        );
    }
}

//! Why a technique was not chosen (M10, GW-03): for each transition, the cheapest option of
//! every other family into the same song, and what made it lose. TX-01 and TX-03 work from
//! the counts.

use serde::{Deserialize, Serialize};

use dj_core::analysis::MixCapability;
use dj_core::config::{PlannerConfig, TempoMatchConfig};
use dj_core::transition::TemplateKind;
use dj_planner::{CostParts, Step};

use crate::set::family;

/// Every family the planner can choose between (the fail-safe crossfade is not a choice).
pub const FAMILIES: [TemplateKind; 18] = [
    TemplateKind::BlendBassSwap,
    TemplateKind::QuickBlend,
    TemplateKind::TempoRampBlend,
    TemplateKind::EchoOut,
    TemplateKind::FilterFade,
    TemplateKind::CutOnOne,
    TemplateKind::VocalSafeBlend,
    TemplateKind::PartSwap,
    TemplateKind::DrumsBridge,
    TemplateKind::AcapellaBridge,
    TemplateKind::HalfDoubleTime,
    TemplateKind::MashupPassage,
    TemplateKind::EchoHold,
    TemplateKind::ReverbWash,
    TemplateKind::RollDrop,
    TemplateKind::DropSwap,
    TemplateKind::DoubleDrop,
    TemplateKind::Reset,
];

/// Why a family lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// A grid or meter is not trusted, so the songs cannot be beat-matched.
    NotBeatMatchable,
    /// The tempo gap is outside what the family allows, or costs more.
    TempoGap,
    /// The tempos already match, so a tempo ramp is not offered.
    TemposMatch,
    /// The keys clash, or a key is unknown (costed as a likely clash).
    KeyClash,
    /// No phrase point fits the family, or its exit and entry moments cost more.
    NoPhrasePoint,
    /// Neither song has a beatless passage to fade across.
    NoBeatlessPassage,
    /// The predicted hole.
    PredictedHole,
    /// The predicted jump.
    PredictedJump,
    /// A predicted bass clash, or a gate the prediction fails (bass clash, key clash).
    PredictedGate,
    /// The technique's own cost.
    BaseCost,
    /// Two bodies or vocals over each other.
    Overlap,
    /// A song below its body level when it changes.
    Level,
    /// The set's energy arc.
    Energy,
    /// It cost less as a step; what follows it decided.
    LookAhead,
    /// It repeats a family or a variant just played, or a moment over the budget (TX-03).
    Variety,
    /// The family plays only with both songs' stems, and they are not ready, or the parts it
    /// moves do not fit here (a line across a handover; TX-06).
    NoStems,
    /// The songs do not fold at double or half time (TX-06).
    NotFolded,
    /// A song lacks stems, or the mashup map has no passage for the pair where the songs
    /// allow it (TX-07).
    NoMashupFit,
    /// A song's vocal lines are unknown, or the vocals cannot be kept apart here (TX-06).
    NoVocalLines,
    /// No entry of the incoming song strong enough for a moment to land on (a hook, a drop,
    /// or a downbeat with drums at body level), or a downbeat is not trusted (TX-09).
    NoStrongEntry,
    /// No drop (a drop swap: no build into a drop in the outgoing song, or no drop in the
    /// incoming one; a double drop: no drop in one of them) (TX-09).
    NoDrop,
    /// The tempos are too close and the energy too even for a reset (TX-09).
    NoGapToReset,
}

impl Cause {
    /// In words.
    pub fn words(self) -> &'static str {
        match self {
            Cause::NotBeatMatchable => "not beat-matchable",
            Cause::TempoGap => "tempo gap",
            Cause::TemposMatch => "tempos already match",
            Cause::KeyClash => "key clash or unknown key",
            Cause::NoPhrasePoint => "no phrase point",
            Cause::NoBeatlessPassage => "no beatless passage",
            Cause::NoStems => "no stems, or the parts do not fit",
            Cause::NoMashupFit => "no stems, or no mashup passage fits",
            Cause::NotFolded => "not at double or half time",
            Cause::NoVocalLines => "vocals unknown or not kept apart",
            Cause::NoStrongEntry => "no strong entry",
            Cause::NoDrop => "no drop (or no build into one)",
            Cause::NoGapToReset => "no tempo gap or change of mood",
            Cause::PredictedHole => "predicted hole",
            Cause::PredictedJump => "predicted jump",
            Cause::PredictedGate => "predicted gate failure",
            Cause::BaseCost => "base cost",
            Cause::Overlap => "overlap",
            Cause::Level => "level",
            Cause::Energy => "energy",
            Cause::LookAhead => "look-ahead",
            Cause::Variety => "repeats what just played",
        }
    }
}

/// The cheapest option of a family that was not chosen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alternative {
    /// The family.
    pub family: String,
    /// Its step cost, when the pair allowed it at all.
    pub cost: Option<f64>,
    /// What made it lose.
    pub cause: Cause,
}

/// What the cause analysis needs to know about the pair beyond the options.
#[derive(Clone, Copy, Debug)]
pub struct PairFacts {
    /// Both songs can be beat-matched.
    pub both_full: bool,
    /// Relative tempo gap after half and double matching, when both tempos are known.
    pub tempo_gap: Option<f64>,
}

/// The relative tempo gap between `a` and `b` BPM after half and double matching, as the
/// planner computes it.
pub fn tempo_gap(a: f64, b: f64, cfg: &TempoMatchConfig) -> f64 {
    let ratios: &[f64] = if cfg.consider_half_double {
        &[1.0, 2.0, 0.5]
    } else {
        &[1.0]
    };
    ratios
        .iter()
        .map(|r| ((b / r) - a).abs() / a.max(1e-9))
        .fold(f64::INFINITY, f64::min)
}

/// Whether a capability allows beat-matching.
pub fn full(c: Option<MixCapability>) -> bool {
    c == Some(MixCapability::Full)
}

/// The part of `alt` that exceeds `chosen` the most.
fn worst_part(alt: &CostParts, chosen: &CostParts) -> Cause {
    let parts = [
        (alt.technique - chosen.technique, Cause::BaseCost),
        (alt.key - chosen.key, Cause::KeyClash),
        (alt.moment - chosen.moment, Cause::NoPhrasePoint),
        (alt.overlap - chosen.overlap, Cause::Overlap),
        (alt.level - chosen.level, Cause::Level),
        (
            alt.predicted_hole - chosen.predicted_hole,
            Cause::PredictedHole,
        ),
        (
            alt.predicted_jump - chosen.predicted_jump,
            Cause::PredictedJump,
        ),
        (
            alt.predicted_gates - chosen.predicted_gates,
            Cause::PredictedGate,
        ),
        (alt.tempo - chosen.tempo, Cause::TempoGap),
        (alt.energy - chosen.energy, Cause::Energy),
        (alt.variety - chosen.variety, Cause::Variety),
    ];
    parts
        .iter()
        .copied()
        .fold((f64::NEG_INFINITY, Cause::BaseCost), |best, p| {
            if p.0 > best.0 { p } else { best }
        })
        .1
}

/// Why a family the pair did not allow at all was not available.
fn absent(t: TemplateKind, facts: PairFacts, cfg: &PlannerConfig) -> Cause {
    let (tempo, mo) = (&cfg.tempo, &cfg.moments);
    match t {
        TemplateKind::BlendBassSwap | TemplateKind::QuickBlend => {
            if !facts.both_full {
                Cause::NotBeatMatchable
            } else if facts.tempo_gap.is_none_or(|g| g > tempo.sync_freely_max) {
                Cause::TempoGap
            } else {
                Cause::NoPhrasePoint
            }
        }
        TemplateKind::TempoRampBlend => {
            if !facts.both_full {
                Cause::NotBeatMatchable
            } else {
                match facts.tempo_gap {
                    Some(g) if g <= tempo.sync_freely_max => Cause::TemposMatch,
                    Some(g) if g <= tempo.sync_with_ramp_max => Cause::NoPhrasePoint,
                    _ => Cause::TempoGap,
                }
            }
        }
        TemplateKind::FilterFade => Cause::NoBeatlessPassage,
        // The big moments (TX-09).
        TemplateKind::DoubleDrop if !facts.both_full => Cause::NotBeatMatchable,
        TemplateKind::DoubleDrop if facts.tempo_gap.is_none_or(|g| g > mo.double_drop_max_gap) => {
            Cause::TempoGap
        }
        TemplateKind::DropSwap if facts.tempo_gap.is_none_or(|g| g > mo.drop_swap_max_gap) => {
            Cause::TempoGap
        }
        TemplateKind::DropSwap | TemplateKind::DoubleDrop => Cause::NoDrop,
        TemplateKind::Reset if facts.tempo_gap.is_some_and(|g| g <= mo.reset_min_tempo_gap) => {
            Cause::NoGapToReset
        }
        TemplateKind::EchoHold
        | TemplateKind::ReverbWash
        | TemplateKind::RollDrop
        | TemplateKind::Reset => Cause::NoStrongEntry,
        // The stem families are synced: past the ramp's reach the tempo is the cause.
        TemplateKind::PartSwap
        | TemplateKind::VocalSafeBlend
        | TemplateKind::DrumsBridge
        | TemplateKind::AcapellaBridge
        | TemplateKind::HalfDoubleTime
        | TemplateKind::MashupPassage
            if facts.both_full && facts.tempo_gap.is_none_or(|g| g > tempo.sync_with_ramp_max) =>
        {
            Cause::TempoGap
        }
        TemplateKind::DrumsBridge | TemplateKind::AcapellaBridge if facts.both_full => {
            Cause::NoStems
        }
        TemplateKind::HalfDoubleTime if facts.both_full => Cause::NotFolded,
        TemplateKind::MashupPassage if facts.both_full => Cause::NoMashupFit,
        TemplateKind::VocalSafeBlend if facts.both_full => Cause::NoVocalLines,
        TemplateKind::PartSwap
        | TemplateKind::VocalSafeBlend
        | TemplateKind::DrumsBridge
        | TemplateKind::AcapellaBridge
        | TemplateKind::HalfDoubleTime
        | TemplateKind::MashupPassage => Cause::NotBeatMatchable,
        _ => Cause::NoPhrasePoint,
    }
}

/// For the step `chosen`, the cheapest option of every other family (`options`: the
/// planner's cheapest option of each technique into the same song) and why it lost.
pub fn alternatives(
    chosen: &Step,
    options: &[Step],
    facts: PairFacts,
    cfg: &PlannerConfig,
) -> Vec<Alternative> {
    let mine = chosen.transition.template;
    FAMILIES
        .iter()
        .copied()
        .filter(|t| *t != mine)
        .map(
            |t| match options.iter().find(|o| o.transition.template == t) {
                Some(o) => Alternative {
                    family: family(t),
                    cost: Some(o.cost),
                    cause: if o.cost <= chosen.cost {
                        Cause::LookAhead
                    } else {
                        worst_part(&o.parts, &chosen.parts)
                    },
                },
                None => Alternative {
                    family: family(t),
                    cost: None,
                    cause: absent(t, facts, cfg),
                },
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_part_that_grew_most_is_the_cause() {
        let chosen = CostParts {
            technique: 1.0,
            key: 0.0,
            ..CostParts::default()
        };
        let alt = CostParts {
            technique: 0.5,
            key: 2.0,
            predicted_hole: 1.0,
            ..CostParts::default()
        };
        assert_eq!(worst_part(&alt, &chosen), Cause::KeyClash);
    }

    #[test]
    fn families_the_pair_does_not_allow_say_why() {
        let tempo = PlannerConfig::default();
        let far = PairFacts {
            both_full: true,
            tempo_gap: Some(0.5),
        };
        assert_eq!(
            absent(TemplateKind::BlendBassSwap, far, &tempo),
            Cause::TempoGap
        );
        assert_eq!(
            absent(TemplateKind::TempoRampBlend, far, &tempo),
            Cause::TempoGap
        );
        assert_eq!(
            absent(TemplateKind::DrumsBridge, far, &tempo),
            Cause::TempoGap
        );
        let same = PairFacts {
            both_full: true,
            tempo_gap: Some(0.0),
        };
        assert_eq!(
            absent(TemplateKind::TempoRampBlend, same, &tempo),
            Cause::TemposMatch
        );
        assert_eq!(
            absent(TemplateKind::BlendBassSwap, same, &tempo),
            Cause::NoPhrasePoint
        );
        let untrusted = PairFacts {
            both_full: false,
            tempo_gap: Some(0.0),
        };
        assert_eq!(
            absent(TemplateKind::QuickBlend, untrusted, &tempo),
            Cause::NotBeatMatchable
        );
        assert_eq!(
            absent(TemplateKind::FilterFade, same, &tempo),
            Cause::NoBeatlessPassage
        );
    }

    #[test]
    fn the_moments_say_what_the_pair_lacks() {
        let cfg = PlannerConfig::default();
        let near = PairFacts {
            both_full: true,
            tempo_gap: Some(0.02),
        };
        assert_eq!(absent(TemplateKind::DropSwap, near, &cfg), Cause::NoDrop);
        assert_eq!(absent(TemplateKind::DoubleDrop, near, &cfg), Cause::NoDrop);
        assert_eq!(absent(TemplateKind::Reset, near, &cfg), Cause::NoGapToReset);
        assert_eq!(
            absent(TemplateKind::EchoHold, near, &cfg),
            Cause::NoStrongEntry
        );
        let far = PairFacts {
            both_full: true,
            tempo_gap: Some(0.3),
        };
        assert_eq!(absent(TemplateKind::DoubleDrop, far, &cfg), Cause::TempoGap);
        assert_eq!(absent(TemplateKind::Reset, far, &cfg), Cause::NoStrongEntry);
    }

    #[test]
    fn half_and_double_tempo_match() {
        let tempo = TempoMatchConfig::default();
        assert!(tempo_gap(70.0, 140.0, &tempo) < 1e-9);
        assert!((tempo_gap(120.0, 126.0, &tempo) - 0.05).abs() < 1e-9);
    }
}

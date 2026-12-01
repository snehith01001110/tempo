//! Transition templates and the beat-domain transition description the planner produces.
//!
//! The planner chooses a template per pair of tracks and fills a [`TransitionSpec`] in beats and
//! bars. Compilation turns it into warp maps and automation lanes in output samples (a
//! [`crate::timeline::Timeline`]); the engine never sees a `TransitionSpec`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::TrackId;

/// The transition techniques the planner can choose from.
///
/// Each template is a pure function from two cue points and their analysis to a
/// [`TransitionSpec`]. Each has preconditions (checked by the planner) and an "express" variant
/// that `skip` uses to leave a track quickly without a hard cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TemplateKind {
    /// The long blend of beatmatched dance music. B enters on a phrase start with its lows
    /// removed; both play for 16, 32 or 64 beats; at a phrase boundary the low band swaps from A
    /// to B over about one beat so only one bassline ever plays; then A fades out.
    ///
    /// Needs: tempo gap within the free-sync limit (after half/double matching), trusted grids
    /// and meter on both tracks, and an overlap of A's outro with B's intro.
    BlendBassSwap,
    /// A short synced blend (8 to 16 beats) when there is no room for a long overlap. A is swept
    /// out with a rising high-pass while B lands on its phrase start.
    ///
    /// Needs: synced pair, trusted grids.
    QuickBlend,
    /// A synced blend for tempo gaps between the free-sync and ramp limits. Tempo moves
    /// gradually (no faster than the configured change per bar) before, during and after the
    /// overlap, so both tracks play at native speed outside it.
    ///
    /// Needs: tempo gap within the ramp limit, trusted grids.
    TempoRampBlend,
    /// Works for any pair. A's last phrase feeds a tempo-synced echo and its dry signal stops on
    /// a phrase boundary; the echo tail decays while B drops on its one. Key and tempo barely
    /// matter because only a decaying tail overlaps B.
    EchoOut,
    /// A filter sweep (low-pass closing or high-pass opening) carries one track out while the
    /// other comes in across a beatless passage, so mismatched beats never play together.
    ///
    /// Needs: a beatless intro on B or a beatless outro on A.
    FilterFade,
    /// A clean edit on a phrase boundary: A stops and B starts on its one, joined by a 5 to 10 ms
    /// crossfade so the cut cannot click. Works for any pair; the classic way to switch genre.
    CutOnOne,
    /// An equal-power crossfade without beat alignment. The fallback when analysis is missing
    /// or untrusted, and the fail-safe when no other plan is valid near the end of a track.
    PlainCrossfade,
}

impl TemplateKind {
    /// Whether the template aligns beat grids (and therefore needs trusted grids and meter).
    pub const fn is_synced(self) -> bool {
        matches!(
            self,
            TemplateKind::BlendBassSwap | TemplateKind::QuickBlend | TemplateKind::TempoRampBlend
        )
    }
}

/// How tempo is handled during a transition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TempoPlan {
    /// Both tracks play at native speed; beats are not aligned.
    Native,
    /// Beats are aligned. B's beat `incoming_bar`'s downbeat + `beats_ratio × m` plays together
    /// with A's beat at the pivot + `m`. Tempo moves from A's tempo to B's tempo over a ramp
    /// that covers the overlap and extends `ramp_before_beats` before it (A alone) and
    /// `ramp_after_beats` after it (B alone), so each track plays at native speed outside the
    /// ramp.
    Synced {
        /// B beats per A beat: 1, or 2 / ½ for double- and half-time matches.
        beats_ratio: f64,
        /// Master beats of ramp before the overlap.
        ramp_before_beats: u32,
        /// Master beats of ramp after the overlap.
        ramp_after_beats: u32,
    },
}

/// A planned transition, in the musical domain.
///
/// Every transition has a pivot: a moment of A (`outgoing_s`) and a moment of B
/// (`incoming_s`) that play at the same output instant. What happens around it depends on the
/// template:
///
/// - synced blends and filter fades: the overlap starts at the pivot and lasts
///   `length_beats` of A;
/// - echo-out: A's echo builds over `length_beats` before the pivot, A's dry signal stops at the
///   pivot and B lands on its one there;
/// - cut: A stops and B starts at the pivot;
/// - plain crossfade: the crossfade starts at the pivot and lasts `length_s`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransitionSpec {
    /// Technique.
    pub template: TemplateKind,
    /// The shortened variant used by `skip`.
    pub express: bool,
    /// Track being mixed out (A).
    pub outgoing: TrackId,
    /// Track being mixed in (B).
    pub incoming: TrackId,
    /// A's bar at the pivot (`None` when A has no usable grid).
    pub outgoing_bar: Option<i32>,
    /// A's time at the pivot, in seconds of A's audio.
    pub outgoing_s: f64,
    /// B's bar at the pivot (`None` when B has no usable grid).
    pub incoming_bar: Option<i32>,
    /// B's time at the pivot, in seconds of B's audio.
    pub incoming_s: f64,
    /// Length in A's beats (see the type's documentation for what it measures per template).
    pub length_beats: u32,
    /// Length in seconds at A's native speed.
    pub length_s: f64,
    /// Tempo handling.
    pub tempo: TempoPlan,
    /// Pitch shift applied to B for as long as it plays, in semitones (normally −1, 0 or +1).
    pub pitch_shift_semitones: i8,
}

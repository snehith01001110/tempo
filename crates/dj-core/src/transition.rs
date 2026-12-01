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

/// How the incoming track's tempo is handled.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TempoPlan {
    /// Both tracks play at native speed; beats are not aligned.
    Native,
    /// The incoming track plays at `ratio` × native speed so its beats land on the outgoing
    /// track's grid (`ratio` already includes any half/double-time mapping).
    Synced {
        /// Playback ratio of the incoming track during the overlap.
        ratio: f64,
    },
    /// Tempo moves gradually so each track plays at native speed outside the overlap.
    Ramp {
        /// Incoming track's playback ratio when the overlap starts.
        start_ratio: f64,
        /// Incoming track's playback ratio when the ramp ends (1.0 = native).
        end_ratio: f64,
        /// Beats over which the ratio moves from `start_ratio` to `end_ratio`.
        ramp_beats: u32,
    },
}

/// A planned transition, in the musical domain (bars and beats).
///
/// Provisional: M3 extends this as the templates are implemented.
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
    /// Bar of A where the transition starts.
    pub outgoing_start_bar: i32,
    /// Bar of B that starts together with `outgoing_start_bar`.
    pub incoming_start_bar: i32,
    /// Overlap length in beats of A's grid.
    pub length_beats: u32,
    /// Tempo handling for B.
    pub tempo: TempoPlan,
    /// Pitch shift applied to B, in semitones (normally −1, 0 or +1).
    pub pitch_shift_semitones: i8,
}

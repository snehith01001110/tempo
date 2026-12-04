//! The mashup map (TX-07, ADR 0035): which songs' parts fit together, one song's vocal over
//! another song's instrumental.
//!
//! An entry is for an ordered pair (the vocal's song, the instrumental's song) and a role: the
//! vocal's song leaves (it is the outgoing song, A, and its vocal sings on over B's music) or
//! arrives (it is the incoming song, B, and its vocal arrives over A's music). The map is not
//! symmetric: a vocal that fits over a song's music says nothing about the other way round.
//! The planner computes it from features (`dj_planner::mashup`); the library stores it per
//! pair; the planner reads it to offer the mashup passage and to tell selection which songs
//! are partners.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::TrackId;

/// Version of how the map is computed. Bump it when the comparison changes: entries of
/// another version are computed again.
pub const MASHUP_MAP_VERSION: u32 = 2;

/// One passage where a song's vocal fits over another song's instrumental.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MashupFit {
    /// The song that gives the vocal.
    pub vocal: TrackId,
    /// The song that gives the instrumental (its own vocal muted by its stem).
    pub music: TrackId,
    /// The vocal's song is the one that leaves (A): its vocal sings on over B's music. False:
    /// it is the one that arrives (B), its vocal over A's music.
    pub vocal_leaves: bool,
    /// The passage's first bar in the vocal's song (a phrase start).
    pub vocal_bar: i32,
    /// The passage's first bar in the instrumental's song (a phrase start).
    pub music_bar: i32,
    /// The passage's length in the vocal's bars.
    pub bars: u32,
    /// Semitones the instrumental's song is shifted by (−2 to +2); the vocal keeps its key.
    /// Always 0 when the vocal's song arrives: the outgoing song is never re-pitched while it
    /// plays.
    pub shift: i8,
    /// Beats of the instrumental's song per beat of the vocal's (1, or 2 and ½ for a pair
    /// folded at double or half time).
    pub beats_ratio: f64,
    /// The instrumental's tempo over the vocal's, after folding, less 1: how far one must be
    /// stretched to meet the other.
    pub stretch: f64,
    /// Mean similarity of the vocal's notes to the shifted instrumental's notes over the sung
    /// beats of the passage, less a bleed term for the instrumental's own vocal (0 to 1;
    /// higher fits better).
    pub score: f32,
}

// Commands compare by value; an entry's numbers are never NaN.
impl Eq for MashupFit {}

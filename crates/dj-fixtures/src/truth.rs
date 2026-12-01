//! Ground truth written next to each fixture.

use dj_core::analysis::SectionRole;
use dj_core::music::Key;
use serde::{Deserialize, Serialize};

use crate::spec::{FixtureSpec, Part, Vocal};

/// Exact facts about a rendered fixture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundTruth {
    /// Fixture name.
    pub name: String,
    /// Sample rate of the audio.
    pub sample_rate_hz: u32,
    /// Total length, in seconds.
    pub duration_s: f64,
    /// Tempo at bar 1, in BPM. For tempo-varying fixtures see `beats[].bpm`.
    pub bpm: f64,
    /// A half- or double-time reading that is also acceptable (see [`FixtureSpec`]).
    pub acceptable_alt_bpm: Option<f64>,
    /// True beats per bar.
    pub beats_per_bar: u8,
    /// Analysis should report low meter confidence (kick only throughout, or not 4/4).
    pub expect_low_meter_confidence: bool,
    /// Every beat, including pickup beats and beats in beatless passages.
    pub beats: Vec<TruthBeat>,
    /// Key of the pitched material; `None` if there is none.
    pub key: Option<Key>,
    /// Sections in order.
    pub sections: Vec<TruthSection>,
    /// Bars where sections start (always downbeats).
    pub boundary_bars: Vec<i32>,
    /// First non-silent sample, in seconds.
    pub audio_start_s: f64,
    /// End of the end-of-track fade; digital silence follows, in seconds.
    pub audio_end_s: f64,
    /// End of the last bar (start of the end-of-track fade), in seconds.
    pub music_end_s: f64,
    /// Peak sample magnitude after normalization and `level_db`.
    pub peak: f32,
    /// Where a recorded fade-out starts, in seconds; `None` for a cold ending.
    #[serde(default)]
    pub fade_out_start_s: Option<f64>,
    /// Every sung line (notes less than a beat apart), in seconds.
    #[serde(default)]
    pub vocal_lines: Vec<TruthSpan>,
    /// What the song opens with.
    #[serde(default)]
    pub intro_kind: IntroKind,
    /// The spec that produced this fixture.
    pub spec: FixtureSpec,
}

/// One beat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthBeat {
    /// Exact beat time, in seconds. Where a kick plays, this is the start of its attack.
    pub time_s: f64,
    /// Bar number (pickup beats are in bar 0).
    pub bar: i32,
    /// 1-based position in the bar.
    pub beat_in_bar: u8,
    /// Local tempo (from this beat to the next), in BPM.
    pub bpm: f64,
    /// A kick starts exactly on this beat.
    pub kick: bool,
    /// Any drum or hat starts exactly on this beat.
    pub percussive_onset: bool,
}

/// One section.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthSection {
    /// First bar.
    pub start_bar: i32,
    /// Length in bars.
    pub bars: u32,
    /// Start time, in seconds.
    pub start_s: f64,
    /// End time, in seconds.
    pub end_s: f64,
    /// Role.
    pub role: SectionRole,
    /// Energy 0..1 (from the spec).
    pub energy: f32,
    /// Has drums of any kind.
    pub has_beat: bool,
    /// Has a kick drum.
    pub has_kick: bool,
    /// Has a bassline.
    pub has_bassline: bool,
    /// Has pitched material.
    pub tonal: bool,
    /// A sung part.
    #[serde(default)]
    pub vocal: Vocal,
    /// What the section is in song terms, when labelled.
    #[serde(default)]
    pub part: Option<Part>,
}

/// A span of time.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TruthSpan {
    /// Start, in seconds.
    pub start_s: f64,
    /// End, in seconds.
    pub end_s: f64,
}

/// What a song opens with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntroKind {
    /// No drums.
    Beatless,
    /// Drums and nothing pitched.
    DrumsOnly,
    /// Drums with bass or harmony.
    #[default]
    FullBand,
    /// A voice from the start.
    VocalFirst,
}

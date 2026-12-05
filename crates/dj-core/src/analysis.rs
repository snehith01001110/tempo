//! Per-track analysis results.
//!
//! Times are seconds from the first decoded frame of the track (after the decoder's gapless
//! trimming, before any silence trimming). Analysis never moves the time origin.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{Digest, TrackId};
use crate::music::{Key, KeyEstimate};

/// The analysis outcome stored for a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AnalysisOutcome {
    /// Analysis finished. Individual fields may still carry low confidence.
    Complete(Box<TrackAnalysis>),
    /// Analysis failed for good (retries exhausted or the file cannot be decoded consistently).
    /// The track stays playable but may only be mixed with a plain crossfade.
    Failed(AnalysisFailure),
}

/// Why analysis failed for good.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AnalysisFailure {
    /// Human-readable reason from the last attempt.
    pub reason: String,
    /// Number of attempts made.
    pub attempts: u32,
    /// Versions in effect for the last attempt.
    pub provenance: AnalysisProvenance,
}

/// What a track may be used for in transitions. Derived by the planner from the analysis and the
/// planner's confidence thresholds; not stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MixCapability {
    /// Any template, including beat-synced ones.
    Full,
    /// Only unsynced templates (echo-out, filter fade, cut, plain crossfade): the beat grid or
    /// meter is not trusted.
    UnsyncedOnly,
    /// Only `PlainCrossfade`: analysis failed, so nothing about the track's structure is known.
    PlainCrossfadeOnly,
}

/// Exactly what produced an analysis. Two analyses with equal provenance and equal content hash
/// are interchangeable; any difference makes the cached result stale.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AnalysisProvenance {
    /// Version of the analysis code (bumped when results change for the same inputs).
    pub analyzer_version: u32,
    /// Fingerprint of the analysis configuration.
    pub config_fingerprint: Digest,
    /// Decoder identity and version, e.g. `symphonia-0.6.1`.
    pub decoder: String,
    /// Beat tracker that actually ran, e.g. `beat_this_full:5f810deb` or `dsp:1`.
    pub beat_tracker: String,
    /// Key detector that actually ran, e.g. `chroma_kk:1`.
    pub key_detector: String,
}

/// Everything known about one track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackAnalysis {
    /// Content hash of the file.
    pub track_id: TrackId,
    /// What produced this analysis.
    pub provenance: AnalysisProvenance,
    /// Native sample rate of the file.
    pub source_sample_rate_hz: u32,
    /// Native channel count of the file.
    pub source_channels: u16,
    /// Decoded length in seconds.
    pub duration_s: f64,
    /// Where the audible content starts and ends.
    pub bounds: AudioBounds,
    /// EBU R128 measurements.
    pub loudness: Loudness,
    /// Beat grid. `None` when the track has no beat anywhere (fully beatless).
    pub grid: Option<BeatGrid>,
    /// Key estimate.
    pub key: KeyEstimate,
    /// Sections in time order, contiguous, covering the audible part of the track.
    pub sections: Vec<Section>,
    /// Mix-in and mix-out cue candidates, best first within each kind.
    pub cues: Vec<Cue>,
    /// Overall track energy, 0..1, comparable across tracks.
    pub energy: f32,
    /// Metadata read from file tags. Hints only: they never override analysis.
    pub tags: TrackTags,
    /// Where and how the track can be mixed (M8). `None` in analyses made before it existed
    /// or for a track without a beat grid.
    #[serde(default)]
    pub mix_map: Option<MixMap>,
    /// Which bars repeat which (AN-01). `None` in analyses made before it existed or for a
    /// track without a beat grid.
    #[serde(default)]
    pub repetition: Option<Repetition>,
    /// Breakdowns, builds and drops in time order (AN-02). Empty in analyses made before it
    /// existed and for a track without a beat grid.
    #[serde(default)]
    pub events: Vec<MusicalEvent>,
    /// The hook (AN-04), when some section material repeats; `None` otherwise.
    #[serde(default)]
    pub hook: Option<Hook>,
    /// Notes per beat (AN-05): for each beat of the grid, the pitch classes (C first) of its
    /// harmonic part (drums removed), tuning-corrected, scaled so the loudest is 255; all zero
    /// for a silent beat. Same length as the grid's beats; empty without a grid and in
    /// analyses made before it existed. Compared directly to find what fits over what (TX-07),
    /// without trusting a key name.
    #[serde(default)]
    pub beat_notes: Vec<[u8; 12]>,
    /// The title tag's words (AN-06, [`crate::words::title_words`]); empty without a title tag
    /// and in analyses made before it existed. The analysis belongs to the audio (one cached
    /// analysis serves every copy of a file), so a file name never enters it: a caller with
    /// the path falls back to [`crate::words::file_name_words`].
    #[serde(default)]
    pub title_words: Vec<String>,
    /// What the song sounds like (AN-06), in raw units; the planner scales it across the
    /// library. `None` in analyses made before it existed.
    #[serde(default)]
    pub character: Option<crate::character::SoundCharacter>,
}

/// What every track keeps in memory of its analysis (PF-06, ADR 0054): what selection's first
/// pass, the library listing and the set's records read. The full analysis (about 80 KB in
/// memory, 150 KB stored) is read only for the tracks a choice looks at closely. Each field is
/// the analysis' own value, so a summary read back gives the same numbers as the analysis.
///
/// It holds nothing that filling a track's activity from its stems or Apple's analysis
/// changes (AN-03, ST-06), so it is made from the stored analysis.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackSummary {
    /// Decoded length in seconds.
    pub duration_s: f64,
    /// Where the audible content starts and ends.
    pub bounds: AudioBounds,
    /// The beat grid's global tempo; `None` without a grid.
    pub bpm: Option<f64>,
    /// The grid's stability, 0..1; `None` without a grid.
    pub grid_stability: Option<f32>,
    /// How sure the bars are, 0..1; `None` without a grid.
    pub meter_confidence: Option<f32>,
    /// Key estimate.
    pub key: KeyEstimate,
    /// Integrated loudness, LUFS.
    pub integrated_lufs: f64,
    /// The mix map's body level, LUFS; `None` without a mix map.
    pub body_lufs: Option<f32>,
    /// Overall track energy, 0..1.
    pub energy: f32,
    /// The sound character's parts that rank its energy in the set besides `energy` (TX-10):
    /// drum density, percussive share, folded tempo and low share; `None` each where unknown.
    pub energy_parts: [Option<f32>; 4],
    /// Title tag.
    pub title: Option<String>,
    /// Artist tag.
    pub artist: Option<String>,
    /// Beat tracker that ran, e.g. `dsp:1`.
    pub beat_tracker: String,
    /// The title's words (AN-06): what links two songs by a word (TX-11).
    #[serde(default)]
    pub title_words: Vec<String>,
    /// The year tag (AN-06): what links a run from one era (TX-11).
    #[serde(default)]
    pub year: Option<i32>,
    /// The sound character (AN-06) without its vocal share, which filling the activity sets:
    /// what "sounds alike" and "contrast" read (TX-11).
    #[serde(default)]
    pub character: Option<crate::character::SoundCharacter>,
}

impl TrackSummary {
    /// Version of the summary's content: a library holding summaries of another version makes
    /// them again from its analyses. 2: title words, year and sound character (TX-11).
    pub const VERSION: u32 = 2;

    /// The summary of `a`.
    pub fn of(a: &TrackAnalysis) -> Self {
        let c = a.character.as_ref();
        Self {
            duration_s: a.duration_s,
            bounds: a.bounds,
            bpm: a.grid.as_ref().map(|g| g.tempo.bpm),
            grid_stability: a.grid.as_ref().map(|g| g.grid_stability),
            meter_confidence: a.grid.as_ref().map(|g| g.meter_confidence),
            key: a.key.clone(),
            integrated_lufs: a.loudness.integrated_lufs,
            body_lufs: a.mix_map.as_ref().map(|m| m.body_lufs),
            energy: a.energy,
            energy_parts: [
                c.and_then(|c| c.drum_density),
                c.and_then(|c| c.percussive_share),
                c.and_then(|c| c.tempo_folded_bpm),
                c.and_then(|c| c.low_share),
            ],
            title: a.tags.title.clone(),
            artist: a.tags.artist.clone(),
            beat_tracker: a.provenance.beat_tracker.clone(),
            title_words: a.title_words.clone(),
            year: a.tags.year,
            character: a.character.clone().map(|mut c| {
                c.vocal_share = None;
                c
            }),
        }
    }
}

/// Which bars repeat which (AN-01): the bar-to-bar similarity of instrumentation and rhythm
/// that sections are found from, kept as a group per bar. Bars of sections that are the same
/// material (two choruses, an intro and an outro made of the same loop) share a group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Repetition {
    /// Bar number of the first entry (bars run on from it, one entry per bar).
    pub first_bar: i32,
    /// The group of each bar: bars with the same number are the same material. Groups are
    /// numbered in order of first appearance from 0.
    pub group: Vec<u32>,
    /// How closely each bar repeats another bar of its group, 0..1: its similarity to the bar in
    /// the same place of the closest other occurrence (0 when the group occurs once).
    pub closeness: Vec<f32>,
}

impl Repetition {
    /// The group of `bar`, if it is covered.
    pub fn group_of(&self, bar: i32) -> Option<u32> {
        usize::try_from(bar - self.first_bar)
            .ok()
            .and_then(|i| self.group.get(i).copied())
    }

    /// In how many separate runs of bars `group` occurs (1 when it never repeats).
    pub fn occurrences(&self, group: u32) -> usize {
        let mut runs = 0;
        let mut inside = false;
        for &g in &self.group {
            if g == group && !inside {
                runs += 1;
            }
            inside = g == group;
        }
        runs
    }
}

/// Where and how a track can be mixed (M8, ADR 0023): its level beat by beat, how it opens
/// and ends, and every phrase boundary with what is sounding around it. The planner chooses
/// exits and entries among `points`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MixMap {
    /// Body level: what the track sounds like when it is going (the 70th percentile of its
    /// short-term loudness, or its integrated loudness if higher, which a song with long
    /// quiet stretches needs), LUFS, before loudness normalization.
    pub body_lufs: f32,
    /// Loudness of each beat of the grid (power mean of momentary loudness over the beat),
    /// LUFS, before normalization. Same length as the grid's beats.
    pub beat_lufs: Vec<f32>,
    /// Level of the band below 150 Hz for each beat, relative to the track's body bass level,
    /// dB (0 is a full bassline, -20 is none).
    pub beat_bass_db: Vec<f32>,
    /// Loudness of each beat in the three bands the engine's EQ splits at (AN-01): low, mid and
    /// high, split by the same Linkwitz-Riley crossovers (`analysis.mix_map.band_low_mid_hz`
    /// and `band_mid_high_hz`, equal to `engine.eq`), K-weighted, both channels summed, as
    /// LUFS over the beat (from 10 ms before its grid time to 10 ms before the next, so its
    /// attack is inside it), before normalization (-70 is silence). The three add up, as powers,
    /// to about the beat's loudness, so the planner can predict a band's kill or a filter as
    /// the engine applies it. Same length as the grid's beats; empty in analyses made before.
    #[serde(default)]
    pub beat_band_lufs: Vec<[f32; 3]>,
    /// What the track opens with.
    pub intro: IntroKind,
    /// Start of the first bar where drums play, in seconds (`None` if they never do).
    pub drums_start_s: Option<f64>,
    /// How it ends.
    pub ending: Ending,
    /// Every phrase boundary (section starts and every 4 bars inside a section).
    pub points: Vec<MixPoint>,
}

/// What a track opens with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntroKind {
    /// No drums.
    Beatless,
    /// Drums and nothing pitched.
    DrumsOnly,
    /// Drums with bass or harmony.
    FullBand,
    /// A voice from the start (needs stems to tell).
    VocalFirst,
}

/// How a track ends.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ending {
    /// The music stops at (or near) full level.
    Cold,
    /// A recorded fade-out: the level falls steadily from `start_s` to the end.
    FadeOut {
        /// Where the fall starts, in seconds.
        start_s: f64,
    },
    /// The last section is much quieter than the body (a soft outro).
    QuietOutro {
        /// Where it starts, in seconds.
        start_s: f64,
    },
}

/// A phrase boundary and what is sounding around it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MixPoint {
    /// Bar it starts (its downbeat).
    pub bar: i32,
    /// Time of that downbeat, in seconds.
    pub time_s: f64,
    /// Index of its section.
    pub section: u32,
    /// The point starts a section.
    pub section_start: bool,
    /// Level over the 2 bars before, relative to body level, LU (0 at body level, negative
    /// quieter).
    pub before_lu: f32,
    /// Level over the 4 bars after, relative to body level, LU.
    pub after_lu: f32,
    /// Drums play in the 2 bars before.
    pub drums_before: bool,
    /// Drums play in the 4 bars after.
    pub drums_after: bool,
    /// Something pitched (bass, chords, voice) plays in the 4 bars after.
    pub pitched_after: bool,
    /// Level of the band below 150 Hz over the 4 bars after, relative to the track's body
    /// (kick drums count), dB.
    pub low_after_db: f32,
    /// The point lies inside (or within two bars of) a recorded fade-out.
    pub in_fade_out: bool,
    /// The point is halfway into a phrase (AN-01): four bars into an eight-bar phrase counted
    /// from its section's start (`analysis.structure.phrase_bars`), not a phrase start. Short
    /// techniques may use these; others keep to phrase starts.
    #[serde(default)]
    pub half_phrase: bool,
    /// Where the voice is around the point (AN-03), when an activity source knows the vocals;
    /// `None` is unknown. Not part of the beat analysis: filled from the stems layer when a set
    /// starts.
    #[serde(default)]
    pub vocal: Option<PointVocal>,
}

/// Where the voice is around a mix point (AN-03).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PointVocal {
    /// A vocal line ended within `analysis.stems.activity.just_ended_beats` before the point.
    pub just_ended: bool,
    /// Beats from the point to the next line's start, when one starts within
    /// `analysis.stems.activity.starts_within_beats`.
    pub starts_within_beats: Option<u32>,
    /// The point falls inside a vocal line.
    pub inside_line: bool,
}

/// Audible extent after leading and trailing silence.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AudioBounds {
    /// First non-silent time, in seconds.
    pub start_s: f64,
    /// End of the last non-silent window, in seconds.
    pub end_s: f64,
}

/// EBU R128 loudness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Loudness {
    /// Integrated loudness, in LUFS.
    pub integrated_lufs: f64,
    /// True peak, in dBTP.
    pub true_peak_dbtp: f64,
    /// Short-term (3 s window) loudness every `short_term_hop_s`, in LUFS.
    pub short_term_lufs: Vec<f32>,
    /// Hop of `short_term_lufs`, in seconds.
    pub short_term_hop_s: f64,
    /// Momentary (400 ms window) loudness every `momentary_hop_s`, in LUFS. Empty in analyses
    /// made before M8.
    #[serde(default)]
    pub momentary_lufs: Vec<f32>,
    /// Hop of `momentary_lufs`, in seconds.
    #[serde(default)]
    pub momentary_hop_s: f64,
    /// Loudness of each `momentary_hop_s` block on its own (K-weighted, ungated), in LUFS:
    /// block k covers `k` to `k + 1` hops. Fine enough to see a half-second break before a
    /// section; the momentary series smooths it over 400 ms. Empty in analyses made before.
    #[serde(default)]
    pub block_lufs: Vec<f32>,
}

/// A tempo estimate.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Tempo {
    /// Global tempo in BPM (median over stable segments).
    pub bpm: f64,
    /// The half- or double-time reading, stored when the evidence for it was close. The planner
    /// considers it when matching tempos.
    pub alt_bpm: Option<f64>,
}

/// One beat of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Beat {
    /// Time in seconds.
    pub time_s: f64,
    /// Bar number. Bar 1 is the first full bar; pickup beats before it are in bar 0.
    pub bar: i32,
    /// Position in the bar, 1-based; 1 is the downbeat.
    pub beat_in_bar: u8,
    /// Weight this beat had in the grid fit, 0..1. Zero means no onset supported it (beatless
    /// passage) and its time was interpolated.
    pub weight: f32,
}

/// A stretch of the grid: either one straight line (constant tempo) or, where the tempo moves
/// (live drummers, drifts), beats that follow the attacks through a local fit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GridSegment {
    /// Index of the first beat in [`BeatGrid::beats`].
    pub first_beat: u32,
    /// Index of the last beat (inclusive).
    pub last_beat: u32,
    /// Tempo of the fitted line (or the mean tempo of a varying segment), in BPM.
    pub bpm: f64,
    /// RMS distance of attack-supported beats from the grid, in milliseconds.
    pub rms_residual_ms: f32,
    /// True for a straight-line (constant-tempo) segment.
    pub constant_tempo: bool,
}

/// The beat grid: every beat of the track, continuous through beatless passages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BeatGrid {
    /// All beats in time order. The grid has no gaps: beatless passages are interpolated.
    pub beats: Vec<Beat>,
    /// Segments covering `beats` in order.
    pub segments: Vec<GridSegment>,
    /// Tempo, with the half/double alternative.
    pub tempo: Tempo,
    /// Beats per bar assumed for bar numbering.
    pub beats_per_bar: u8,
    /// How well the beats fit straight-line segments, 0..1. Low values forbid synced transitions.
    pub grid_stability: f32,
    /// Confidence that bars really have `beats_per_bar` beats and that the downbeat phase is
    /// right, 0..1. Comes from the track-wide downbeat vote. Low values forbid synced
    /// transitions.
    pub meter_confidence: f32,
}

impl BeatGrid {
    /// The downbeats (beat 1 of each bar), in time order.
    pub fn downbeats(&self) -> impl Iterator<Item = &Beat> {
        self.beats.iter().filter(|b| b.beat_in_bar == 1)
    }

    /// Time of the downbeat of `bar`, if the grid covers it.
    pub fn bar_start_s(&self, bar: i32) -> Option<f64> {
        self.downbeats().find(|b| b.bar == bar).map(|b| b.time_s)
    }
}

/// The musical role of a section, for transition planning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SectionRole {
    /// Opening material meant for mixing in: usually sparse, often drums only.
    Intro,
    /// Lower-energy body material (verse, breakdown).
    Low,
    /// Higher-energy body material (chorus, drop).
    High,
    /// Closing material meant for mixing out.
    Outro,
}

/// A structural section between two boundaries. Boundaries sit on downbeats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    /// Bar the section starts on.
    pub start_bar: i32,
    /// Length in bars. Often a multiple of 4 or 8, but not necessarily.
    pub bars: u32,
    /// Start time, in seconds.
    pub start_s: f64,
    /// End time, in seconds.
    pub end_s: f64,
    /// Musical role.
    pub role: SectionRole,
    /// Energy relative to the track, 0..1.
    pub energy: f32,
    /// Whether the section has a steady beat.
    pub has_beat: bool,
    /// Whether the section has bass or kick in the low band.
    pub has_bass: bool,
    /// Vocal activity 0..1. `None` until stem separation exists (M6).
    pub vocal_activity: Option<f32>,
    /// Strength of the boundary at the section start, 0..1.
    pub boundary_strength: f32,
    /// What the section is in song terms (AN-02), with a confidence; `None` in analyses made
    /// before it existed. [`Section::role`] stays as the coarse energy role.
    #[serde(default)]
    pub label: Option<SectionLabel>,
}

/// What a section is in song terms (AN-02, ADR 0032).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SectionLabel {
    /// The part.
    pub kind: SectionKind,
    /// How sure the label is, 0..1: 1 where an event or the hook decides it, lower where only
    /// the section's place in the song does.
    pub confidence: f32,
}

/// The parts of a song (AN-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SectionKind {
    /// Opening material before the song proper: the first section, unless it is material the
    /// body repeats.
    Intro,
    /// Body material that is not the hook.
    Verse,
    /// The hook (chorus): the section material that scores highest for repetition, singing and
    /// loudness (AN-04).
    Hook,
    /// Material heard once, after the hook has come round twice.
    Bridge,
    /// Inside the body, at least four bars without drums or without the low band.
    Breakdown,
    /// The bars before a drop that raise the tension: drums without the bass, or attacks
    /// getting denser or brighter while the low band stays out.
    Build,
    /// The section a drop lands on.
    Drop,
    /// Closing material after the song proper.
    Outro,
}

/// A musical event found in the signal (AN-02, ADR 0032).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MusicalEvent {
    /// Which event.
    pub kind: EventKind,
    /// The bar it starts on (a drop: the bar it lands on).
    pub start_bar: i32,
    /// Its length in bars (0 for a drop, which is a downbeat).
    pub bars: u32,
    /// Start time, seconds (a drop: its downbeat).
    pub start_s: f64,
    /// End time, seconds (a drop: its downbeat).
    pub end_s: f64,
    /// How strong it is: a drop's rise of the bass from the two bars before to the two after,
    /// dB; a breakdown's depth, how far its low band sits below the body's, dB; a build's
    /// rise of attack density over it, relative (0 for a build of drums without the bass).
    pub strength: f32,
}

/// The kinds of musical event (AN-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Inside the body, at least four bars where the drums or the low band are absent.
    Breakdown,
    /// At least two bars ending where a drop lands: drums without the bass, or attacks getting
    /// steadily denser or brighter while the low band is absent or falling.
    Build,
    /// A downbeat where the bass returns to its body level, with drums, after a build or a
    /// breakdown.
    Drop,
}

/// A run of bars.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BarSpan {
    /// First bar.
    pub start_bar: i32,
    /// Length in bars.
    pub bars: u32,
    /// Start time, seconds.
    pub start_s: f64,
    /// End time, seconds.
    pub end_s: f64,
}

/// The hook (AN-04, ADR 0032): the section material a crowd knows the song by.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hook {
    /// Its repetition group ([`Repetition::group`]).
    pub group: u32,
    /// Every section of that material, in time order (the first and the last are the first
    /// and last occurrences).
    pub occurrences: Vec<BarSpan>,
    /// The strongest four to eight bars inside it, phrase-aligned from an occurrence's start:
    /// the part a tease plays.
    pub strongest: BarSpan,
    /// Its score: occurrences × how much of it is sung × its loudness percentile in the song.
    pub score: f32,
    /// Whether vocal activity was known when it was chosen (without it every section counts as
    /// half sung, so repetition and level decide).
    pub vocals_known: bool,
}

/// Mix-in or mix-out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CueKind {
    /// A point where the track can enter: a phrase start early in the track.
    MixIn,
    /// A point where the track can start leaving: a phrase start late in the track.
    MixOut,
}

/// A cue candidate: a phrase start suitable for entering or leaving the track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    /// Mix-in or mix-out.
    pub kind: CueKind,
    /// Bar the cue sits on (a downbeat).
    pub bar: i32,
    /// Time of that downbeat, in seconds.
    pub time_s: f64,
    /// Index into [`TrackAnalysis::sections`] of the section starting at or containing the cue.
    pub section: u32,
    /// Whether the material after (mix-in) or before (mix-out) the cue has a beat.
    pub has_beat: bool,
    /// Whether that material has bass.
    pub has_bass: bool,
    /// Energy of that material, 0..1.
    pub energy: f32,
    /// Suitability, 0..1; higher is better.
    pub score: f32,
}

/// Where a tag value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TagSource {
    /// ID3v2 `TBPM`.
    Id3Tbpm,
    /// ID3v2 `TKEY`.
    Id3Tkey,
    /// MP4 `tmpo` atom.
    Mp4Tmpo,
    /// MP4 freeform `com.apple.iTunes:initialkey`.
    Mp4InitialKey,
    /// Vorbis comment `BPM`.
    VorbisBpm,
    /// Vorbis comment `INITIALKEY` or `KEY`.
    VorbisKey,
}

/// A tag value: the raw text, what it parsed to (if anything), and where it came from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TagValue<T> {
    /// The tag text as found.
    pub raw: String,
    /// The parsed value, if the text was understood.
    pub parsed: Option<T>,
    /// Which tag it came from.
    pub source: TagSource,
}

/// Metadata from file tags. BPM and key are hints: recorded with their source and shown next to
/// the analysis in reports, never used in place of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackTags {
    /// Title.
    pub title: Option<String>,
    /// Artist (used for artist separation).
    pub artist: Option<String>,
    /// Album.
    pub album: Option<String>,
    /// Album artist (AN-06).
    #[serde(default)]
    pub album_artist: Option<String>,
    /// Year of release or recording, the first one the file names (AN-06).
    #[serde(default)]
    pub year: Option<i32>,
    /// Genre, as the tag says it (AN-06).
    #[serde(default)]
    pub genre: Option<String>,
    /// BPM hint.
    pub bpm: Option<TagValue<f64>>,
    /// Key hint.
    pub key: Option<TagValue<Key>>,
}

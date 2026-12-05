//! `GET /v1/tracks/{id}` (HU-02): everything a screen needs to draw a track besides its
//! waveform: beats, bars, phrases, sections, cues, the mix map and a loudness overview. Built
//! from the analysis in memory when a set starts.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use dj_core::analysis::TrackAnalysis;
use dj_core::analysis::{
    CueKind, Ending, Hook, IntroKind, MixPoint, MusicalEvent, SectionLabel, SectionRole,
};
use dj_core::character::SoundCharacter;
use dj_core::config::{ConfidenceConfig, PlannerConfig};
use dj_core::visuals::LaneKind;
use dj_planner::PlanTrack;

use crate::library::LibraryTrack;

/// The quietest and loudest levels the overview's bytes span, LUFS.
pub const OVERVIEW_RANGE_LUFS: (f32, f32) = (-60.0, 0.0);

/// A bar and when it starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BarView {
    /// Bar number (bar 1 is the first full bar).
    pub bar: i32,
    /// Time of its first beat, seconds of the track.
    pub time_s: f64,
}

/// A section of the track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionView {
    /// Start, seconds.
    pub start_s: f64,
    /// End, seconds.
    pub end_s: f64,
    /// What the section is (intro, body, …).
    pub role: SectionRole,
    /// First bar.
    pub start_bar: i32,
    /// Length in bars.
    pub bars: u32,
    /// What it is in song terms (AN-02: intro, verse, hook, bridge, breakdown, build, drop,
    /// outro) with a confidence; `null` from an analysis made before labels existed.
    #[serde(default)]
    pub label: Option<SectionLabel>,
}

/// Where a song's vocal lines come from (AN-03, ST-06).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VocalSource {
    /// Its separated vocal stem (the personal build, or stems another program made).
    Stems,
    /// The system's own analysis of the music (Apple's Music Understanding, macOS 27 and
    /// later): the sellable build's ears.
    System,
}

/// A song's vocal lines and where they come from, as known when the set started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VocalsView {
    /// Where they come from.
    pub source: VocalSource,
    /// Each sung line's start and end, seconds of the song, in time order; empty when the
    /// source hears no voice.
    pub lines: Vec<[f64; 2]>,
}

/// A cue: a place the DJ may mix at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CueView {
    /// Mix-in or mix-out.
    pub kind: CueKind,
    /// Its bar.
    pub bar: i32,
    /// Its time, seconds.
    pub time_s: f64,
}

/// What the mix map says about a track (ADR 0023).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MixMapView {
    /// Body level, LUFS.
    pub body_lufs: f32,
    /// How it starts.
    pub intro: IntroKind,
    /// When its drums start, seconds.
    pub drums_start_s: Option<f64>,
    /// How it ends.
    pub ending: Ending,
    /// Places it can be left or entered, every four bars.
    pub points: Vec<MixPoint>,
}

/// The track's shape: loudness in 100 ms blocks as bytes over [`OVERVIEW_RANGE_LUFS`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OverviewView {
    /// Seconds per value.
    pub hop_s: f64,
    /// LUFS that byte 0 stands for.
    pub floor_lufs: f32,
    /// LUFS that byte 255 stands for.
    pub ceiling_lufs: f32,
    /// One byte per block; empty when the analysis has none.
    pub values: Vec<u8>,
}

/// The track's waveform, if one is stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaveformInfo {
    /// Its key: fetch `/v1/tracks/{id}/waveform?v=<key>` to cache it for good.
    pub key: String,
    /// Its lanes, in order.
    pub lanes: Vec<LaneKind>,
}

/// `GET /v1/tracks/{id}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackDetailView {
    /// What `/v1/library` says about it.
    pub track: LibraryTrack,
    /// First audible time, seconds.
    pub audible_start_s: f64,
    /// Last audible time, seconds.
    pub audible_end_s: f64,
    /// How sure the key detector was, 0 to 1; `null` without a key.
    pub key_confidence: Option<f32>,
    /// Why it cannot be beat-matched, in plain words; `null` when it can.
    pub limited_because: Option<String>,
    /// Integrated loudness, LUFS.
    pub integrated_lufs: Option<f64>,
    /// Beat times, seconds.
    pub beats: Vec<f64>,
    /// Beats in a bar.
    pub beats_per_bar: Option<u8>,
    /// Every bar and its first beat.
    pub bars: Vec<BarView>,
    /// Bars where a phrase starts.
    pub phrase_starts: Vec<i32>,
    /// Sections.
    pub sections: Vec<SectionView>,
    /// Cues.
    pub cues: Vec<CueView>,
    /// The mix map, when the analysis has one.
    pub mix_map: Option<MixMapView>,
    /// Loudness overview.
    pub overview: OverviewView,
    /// The stored waveform (`null` until the track has been loaded once).
    pub waveform: Option<WaveformInfo>,
    /// Whether artwork can be asked for at `/v1/tracks/{id}/art` (the track has a file);
    /// that answers `404` when the file has no cover and none lies beside it.
    pub art: bool,
    /// Whether its separated stems are ready: the planner may hand vocals over through stem
    /// lanes (ST-04).
    pub stems: bool,
    /// Its stem waveforms (drums, bass, vocals and other, with the mix waveform's points), at
    /// `/v1/tracks/{id}/stems/waveform?v=<key>`, once its stems are ready.
    #[serde(default)]
    pub stem_waveform: Option<WaveformInfo>,
    /// Breakdowns, builds and drops in time order (AN-02); empty when none was found or the
    /// analysis is older.
    #[serde(default)]
    pub events: Vec<MusicalEvent>,
    /// The hook (AN-04): its occurrences and its strongest bars; `null` when no material
    /// repeats.
    #[serde(default)]
    pub hook: Option<Hook>,
    /// Its vocal lines, when a source that knows the vocals was there at the set's start
    /// (AN-03); `null` is unknown.
    #[serde(default)]
    pub vocals: Option<VocalsView>,
    /// How clearly its key wins over the next best (AN-05), 0 to 2; `null` without a key.
    #[serde(default)]
    pub key_margin: Option<f32>,
    /// Genre, as its tag says (AN-06).
    #[serde(default)]
    pub genre: Option<String>,
    /// Year of release or recording, from its tags (AN-06).
    #[serde(default)]
    pub year: Option<i32>,
    /// The words its title links by (AN-06): from the title tag, else from the file's name.
    #[serde(default)]
    pub title_words: Vec<String>,
    /// What it sounds like, in raw units (AN-06); `null` from an older analysis.
    #[serde(default)]
    pub character: Option<SoundCharacter>,
}

/// Why a track cannot be beat-matched, in plain words.
fn limited(t: &PlanTrack, cfg: &ConfidenceConfig) -> Option<String> {
    let Some(a) = t.summary() else {
        return Some("its analysis failed: it will be mixed with a plain crossfade".into());
    };
    match (a.grid_stability, a.meter_confidence) {
        (None, _) | (_, None) => {
            Some("no steady beat found: it will be mixed without beat-matching".into())
        }
        (Some(stability), _) if stability < cfg.min_grid_stability_for_sync => Some(
            "its beat is not steady enough to lock to: it will be mixed without beat-matching"
                .into(),
        ),
        (_, Some(meter)) if meter < cfg.min_meter_confidence_for_sync => {
            Some("its bars are not certain: it will be mixed without beat-matching".into())
        }
        _ => None,
    }
}

fn overview(a: Option<&TrackAnalysis>) -> OverviewView {
    let (floor, ceiling) = OVERVIEW_RANGE_LUFS;
    let Some(l) = a.map(|a| &a.loudness) else {
        return OverviewView {
            floor_lufs: floor,
            ceiling_lufs: ceiling,
            ..OverviewView::default()
        };
    };
    let byte = |v: f32| {
        if v.is_finite() {
            (((v - floor) / (ceiling - floor)).clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    OverviewView {
        hop_s: l.momentary_hop_s,
        floor_lufs: floor,
        ceiling_lufs: ceiling,
        values: l.block_lufs.iter().map(|v| byte(*v)).collect(),
    }
}

/// What a track's detail shows besides its analysis.
#[derive(Clone, Debug, Default)]
pub struct DetailParts {
    /// The stored waveform's key and lanes, if any.
    pub waveform: Option<WaveformInfo>,
    /// Whether artwork can be asked for (the track has a file).
    pub art: bool,
    /// Its vocal lines, where a source knew them at the set's start.
    pub vocals: Option<VocalsView>,
    /// The words of its file's name, for a song without a title tag.
    pub name_words: Vec<String>,
}

/// The detail of `t` as the planner sees it, from its analysis `a` (read when asked: the
/// planner keeps only a summary of every track, PF-06), its entry in the library `listed`,
/// and `parts`. `config` is the planner's (its confidence thresholds and phrase length).
pub fn track_detail(
    t: &PlanTrack,
    a: Option<&TrackAnalysis>,
    config: &PlannerConfig,
    listed: LibraryTrack,
    parts: DetailParts,
) -> TrackDetailView {
    let DetailParts {
        waveform,
        art,
        vocals,
        name_words,
    } = parts;
    let grid = a.and_then(|a| a.grid.as_ref());
    TrackDetailView {
        track: listed,
        audible_start_s: a.map_or(0.0, |a| a.bounds.start_s),
        audible_end_s: a.map_or(t.duration_s, |a| a.bounds.end_s.min(t.duration_s)),
        key_confidence: a.and_then(|a| a.key.key.map(|_| a.key.confidence)),
        limited_because: limited(t, &config.confidence),
        integrated_lufs: a.map(|a| a.loudness.integrated_lufs),
        beats: grid.map_or_else(Vec::new, |g| g.beats.iter().map(|b| b.time_s).collect()),
        beats_per_bar: grid.map(|g| g.beats_per_bar),
        bars: grid.map_or_else(Vec::new, |g| {
            g.downbeats()
                .map(|b| BarView {
                    bar: b.bar,
                    time_s: b.time_s,
                })
                .collect()
        }),
        phrase_starts: a.map_or_else(Vec::new, |a| {
            dj_planner::phrase_starts_of(a, config.transitions.phrase_bars)
        }),
        sections: a.map_or_else(Vec::new, |a| {
            a.sections
                .iter()
                .map(|s| SectionView {
                    start_s: s.start_s,
                    end_s: s.end_s,
                    role: s.role,
                    start_bar: s.start_bar,
                    bars: s.bars,
                    label: s.label,
                })
                .collect()
        }),
        cues: a.map_or_else(Vec::new, |a| {
            a.cues
                .iter()
                .map(|c| CueView {
                    kind: c.kind,
                    bar: c.bar,
                    time_s: c.time_s,
                })
                .collect()
        }),
        mix_map: a.and_then(|a| a.mix_map.as_ref()).map(|m| MixMapView {
            body_lufs: m.body_lufs,
            intro: m.intro,
            drums_start_s: m.drums_start_s,
            ending: m.ending,
            points: m.points.clone(),
        }),
        overview: overview(a),
        waveform,
        art,
        stems: t.has_stems,
        stem_waveform: None,
        events: a.map_or_else(Vec::new, |a| a.events.clone()),
        hook: a.and_then(|a| a.hook.clone()),
        vocals,
        key_margin: a.and_then(|a| a.key.key.map(|_| a.key.margin)),
        genre: a.and_then(|a| a.tags.genre.clone()),
        year: a.and_then(|a| a.tags.year),
        title_words: match a.map(|a| &a.title_words) {
            Some(w) if !w.is_empty() => w.clone(),
            _ => name_words,
        },
        character: a.and_then(|a| a.character.clone()),
    }
}

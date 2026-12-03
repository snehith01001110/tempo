//! `GET /v1/tracks/{id}` (HU-02): everything a screen needs to draw a track besides its
//! waveform: beats, bars, phrases, sections, cues, the mix map and a loudness overview. Built
//! from the analysis in memory when a set starts.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use dj_core::analysis::{CueKind, Ending, IntroKind, MixPoint, SectionRole};
use dj_core::config::ConfidenceConfig;
use dj_core::visuals::LaneKind;
use dj_planner::{PlanTrack, Planner};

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
}

/// Why a track cannot be beat-matched, in plain words.
fn limited(t: &PlanTrack, cfg: &ConfidenceConfig) -> Option<String> {
    let Some(a) = t.analysis.as_deref() else {
        return Some("its analysis failed: it will be mixed with a plain crossfade".into());
    };
    match &a.grid {
        None => Some("no steady beat found: it will be mixed without beat-matching".into()),
        Some(g) if g.grid_stability < cfg.min_grid_stability_for_sync => Some(
            "its beat is not steady enough to lock to: it will be mixed without beat-matching"
                .into(),
        ),
        Some(g) if g.meter_confidence < cfg.min_meter_confidence_for_sync => {
            Some("its bars are not certain: it will be mixed without beat-matching".into())
        }
        Some(_) => None,
    }
}

fn overview(t: &PlanTrack) -> OverviewView {
    let (floor, ceiling) = OVERVIEW_RANGE_LUFS;
    let Some(l) = t.analysis.as_deref().map(|a| &a.loudness) else {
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

/// The detail of `t` as the planner sees it. `waveform` is the stored waveform's key and
/// lanes, if any; `art` whether artwork exists.
pub fn track_detail(
    t: &PlanTrack,
    planner: &Planner,
    listed: LibraryTrack,
    waveform: Option<WaveformInfo>,
    art: bool,
) -> TrackDetailView {
    let a = t.analysis.as_deref();
    let grid = a.and_then(|a| a.grid.as_ref());
    TrackDetailView {
        track: listed,
        audible_start_s: a.map_or(0.0, |a| a.bounds.start_s),
        audible_end_s: a.map_or(t.duration_s, |a| a.bounds.end_s.min(t.duration_s)),
        key_confidence: a.and_then(|a| a.key.key.map(|_| a.key.confidence)),
        limited_because: limited(t, &planner.config().confidence),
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
        phrase_starts: planner
            .phrase_starts(t.id)
            .map(<[i32]>::to_vec)
            .unwrap_or_default(),
        sections: a.map_or_else(Vec::new, |a| {
            a.sections
                .iter()
                .map(|s| SectionView {
                    start_s: s.start_s,
                    end_s: s.end_s,
                    role: s.role,
                    start_bar: s.start_bar,
                    bars: s.bars,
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
        overview: overview(t),
        waveform,
        art,
        stems: t.has_stems,
        stem_waveform: None,
    }
}

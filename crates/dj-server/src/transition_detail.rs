//! `GET /v1/transitions/{id}` (HU-05): how a transition aligns the two songs, what the mixer
//! does, what the planner predicted and why it chose it. Built by the control loop when the
//! plan changes, never per tick.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use dj_core::analysis::MixPoint;
use dj_core::stems::Stem;
use dj_core::timeline::{AutomationLane, Clip, DeckLanes};
use dj_core::transition::{ClipRole, TemplateKind, TransitionSpec};
use dj_planner::{AuditionNote, CostParts};

use crate::record::Cause;

/// A point of a curve: output time (seconds) and a value.
pub type CurvePoint = [f64; 2];

/// One automation lane of a deck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LaneView {
    /// The parameter: `gain`, `eq_low`, `eq_mid`, `eq_high`, `hpf_hz`, `lpf_hz`, `filter_q`,
    /// `echo_send`, `echo_feedback`, `pitch_semitones`, `echo_hold`, `echo_return`,
    /// `reverb_send`, `varispeed` (rate), or `stem_drums` and the other stems.
    pub param: String,
    /// Its breakpoints: output seconds and value (linear gain, hertz, semitones).
    pub points: Vec<CurvePoint>,
}

/// One clip of a transition: its outgoing or incoming song, or a clip it added (EN-02).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeckView {
    /// Track id.
    pub track: String,
    /// What the clip is to the transition: `outgoing`, `incoming`, or one it added (`tease`,
    /// `acapella`, `loop`; ADR 0025).
    pub role: ClipRole,
    /// The stems the clip plays; absent: the whole track (ADR 0025, EN-02).
    pub sources: Option<Vec<Stem>>,
    /// Output seconds against the song's own seconds, where the playing speed changes (a
    /// passage at constant speed is two points).
    pub warp: Vec<CurvePoint>,
    /// Its automation, only the lanes it has.
    pub lanes: Vec<LaneView>,
    /// Its constant loudness trim, dB.
    pub trim_db: f32,
    /// Its own tempo, when it has a grid.
    pub native_bpm: Option<f64>,
    /// Its tempo as played at the pivot.
    pub played_bpm: Option<f64>,
    /// Pitch shift at the pivot, semitones.
    pub pitch_semitones: f32,
}

/// A song the DJ compared for the slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CandidateView {
    /// Track id.
    pub track: String,
    /// The technique it would have come in with.
    pub template: TemplateKind,
    /// Its step cost (lower is better).
    pub cost: f64,
    /// The cost by part.
    pub parts: CostParts,
    /// The cheapest look-ahead path through it, if one survived.
    pub path_cost: Option<f64>,
    /// It is the one chosen.
    pub chosen: bool,
}

/// The best option of one technique for this pair.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TechniqueView {
    /// The technique.
    pub template: TemplateKind,
    /// Its step cost.
    pub cost: f64,
    /// The cost by part.
    pub parts: CostParts,
    /// Where it would leave the outgoing song, seconds of it.
    pub exit_s: f64,
    /// Where it would enter the incoming one, seconds of it.
    pub entry_s: f64,
    /// Its length, beats.
    pub length_beats: u32,
}

/// The planner's prediction of the mix's loudness (TR-09).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PredictionView {
    /// Output time of the first value, seconds.
    pub start_s: f64,
    /// Seconds between values.
    pub step_s: f64,
    /// The mix's momentary loudness, LUFS.
    pub mix_lufs: Vec<f32>,
    /// The outgoing song's part, LUFS.
    pub a_lufs: Vec<f32>,
    /// The incoming song's part, LUFS.
    pub b_lufs: Vec<f32>,
    /// Predicted hole, LU.
    pub hole_lu: f64,
    /// Predicted jump, dB.
    pub jump_db: f64,
    /// The hole the planner tolerates before it costs, LU.
    pub hole_limit_lu: f64,
    /// The jump the planner tolerates before it costs, dB.
    pub jump_limit_db: f64,
}

/// What the played transition measured (FB-05), once measured.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeasuredView {
    /// Every gate met.
    pub passed: bool,
    /// Hole, LU.
    pub hole_lu: f32,
    /// Jump, dB.
    pub jump_db: f32,
    /// Beat offset median, ms (synced blends with clear hits).
    pub beat_median_ms: Option<f32>,
    /// The gates it failed, in words.
    pub failures: Vec<String>,
    /// Output time of `mix_lufs[0]`, seconds.
    pub mix_start_s: f64,
    /// The mix's measured momentary loudness every 0.1 s, LUFS.
    pub mix_lufs: Vec<f32>,
}

/// `GET /v1/transitions/{id}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionDetailView {
    /// Its id.
    pub id: String,
    /// Its recipe hash.
    pub recipe: String,
    /// The technique.
    pub template: TemplateKind,
    /// Outgoing track id.
    pub from: String,
    /// Incoming track id.
    pub to: String,
    /// Output time it starts, seconds.
    pub start_s: f64,
    /// Output time of its pivot, seconds.
    pub pivot_s: f64,
    /// Output time the outgoing song is out, seconds.
    pub outgoing_end_s: f64,
    /// Output time it is over, seconds.
    pub end_s: f64,
    /// Everything the planner chose.
    pub spec: TransitionSpec,
    /// Why it happens.
    pub cause: Cause,
    /// Its step cost.
    pub cost: f64,
    /// The cost by part.
    pub parts: CostParts,
    /// The songs the DJ compared, best step cost first (empty when not its own choice).
    pub shortlist: Vec<CandidateView>,
    /// Rank (from 0) of the chosen song by step cost among all compared.
    pub chosen_rank: Option<usize>,
    /// The best option of each technique for this pair, cheapest first (the next transition
    /// only; empty for the others).
    pub techniques: Vec<TechniqueView>,
    /// The outgoing deck, then the incoming one.
    pub decks: Vec<DeckView>,
    /// The outgoing song's mix point at the exit.
    pub exit_point: Option<MixPoint>,
    /// The incoming song's mix point at the entry.
    pub entry_point: Option<MixPoint>,
    /// The planner's prediction.
    pub prediction: Option<PredictionView>,
    /// What it measured, once played and measured.
    pub measured: Option<MeasuredView>,
    /// How it was settled before it played (TX-04, ADR 0034): the candidates the audition
    /// rendered, each one's measured hole and jump and the gates it failed, the repairs that
    /// made what plays; absent when no audition has settled it (yet).
    pub audition: Option<AuditionNote>,
    /// The style it is planned at, 0 (regular) to 1 (funky) (TX-10, ADR 0036): the set's
    /// style while it waits, its record's once it has started (SH-10).
    #[serde(default)]
    pub style: Option<f64>,
}

/// Breakpoints of a lane in output seconds.
fn points(lane: &AutomationLane, sr: f64) -> Vec<CurvePoint> {
    lane.points
        .iter()
        .map(|p| [p.at as f64 / sr, f64::from(p.value)])
        .collect()
}

/// Every lane a deck has.
pub fn lanes(l: &DeckLanes, sr: f64) -> Vec<LaneView> {
    let mut out = Vec::new();
    let mut add = |param: &str, lane: &Option<AutomationLane>| {
        if let Some(lane) = lane {
            out.push(LaneView {
                param: param.to_owned(),
                points: points(lane, sr),
            });
        }
    };
    add("gain", &l.gain);
    add("eq_low", &l.eq_low);
    add("eq_mid", &l.eq_mid);
    add("eq_high", &l.eq_high);
    add("hpf_hz", &l.hpf_hz);
    add("lpf_hz", &l.lpf_hz);
    add("filter_q", &l.filter_q);
    add("echo_send", &l.echo_send);
    add("echo_feedback", &l.echo_feedback);
    add("pitch_semitones", &l.pitch_semitones);
    add("echo_hold", &l.echo_hold);
    add("echo_return", &l.echo_return);
    add("reverb_send", &l.reverb_send);
    add("varispeed", &l.varispeed);
    if let Some(s) = &l.stems {
        add("stem_drums", &s.drums);
        add("stem_bass", &s.bass);
        add("stem_vocals", &s.vocals);
        add("stem_other", &s.other);
    }
    out
}

/// A clip's warp map in seconds, thinned to where the speed changes.
pub fn warp(clip: &Clip, sr: f64) -> Vec<CurvePoint> {
    let a = &clip.warp.anchors;
    let mut out: Vec<CurvePoint> = Vec::new();
    for (i, p) in a.iter().enumerate() {
        let here = [p.output_sample as f64 / sr, p.source_frame / sr];
        let keep = i == 0 || i + 1 == a.len() || p.is_jump() || {
            let (prev, next) = (a[i - 1], a[i + 1]);
            let slope = |x: &dj_core::timeline::WarpAnchor, y: &dj_core::timeline::WarpAnchor| {
                (y.source_frame - x.leaves_from())
                    / (y.output_sample as f64 - x.output_sample as f64).max(1.0)
            };
            (slope(&prev, p) - slope(p, &next)).abs() > 1e-6
        };
        if keep {
            out.push(here);
        }
        // A jump (ADR 0025): the curve drops (or rises) straight to where playback continues.
        if let Some(to) = p.jump_to {
            out.push([here[0], to / sr]);
        }
    }
    out
}

/// The lane value of `lane` at output sample `t`, or `default`.
pub fn lane_at(lane: Option<&AutomationLane>, t: u64, default: f32) -> f32 {
    lane.and_then(|l| l.value_at(t)).unwrap_or(default)
}

/// One played transition in the set log (HU-20).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetLogEntry {
    /// Its id.
    pub id: String,
    /// Output time it started, seconds.
    pub start_s: f64,
    /// Outgoing song.
    pub from: crate::api::TrackView,
    /// Incoming song.
    pub to: crate::api::TrackView,
    /// The technique.
    pub template: TemplateKind,
    /// Why it happened.
    pub cause: Cause,
    /// Its step cost.
    pub cost: f64,
    /// The cost by part.
    pub parts: CostParts,
    /// Predicted hole, LU, and jump, dB.
    pub predicted: Option<[f64; 2]>,
    /// The host's rating, if any.
    pub rating: Option<crate::feedback::RatingView>,
    /// What it measured, once measured.
    pub measured: Option<MeasuredView>,
    /// The style its record keeps, 0 (regular) to 1 (funky) (TX-10); absent before TX-10.
    #[serde(default)]
    pub style: Option<f64>,
    /// The link its record keeps, when a link helped choose the incoming song (TX-11).
    #[serde(default)]
    pub link: Option<dj_core::transition::SongLink>,
}

/// `GET /v1/transitions`: this set's played transitions, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetLogView {
    /// The set.
    pub session_id: String,
    /// Played transitions, newest first.
    pub transitions: Vec<SetLogEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use dj_core::ids::{Digest, TrackId};
    use dj_core::timeline::{MediaRef, WarpAnchor, WarpMap};

    #[test]
    fn a_loop_shows_in_the_warp_curve_as_a_drop_back() {
        let clip = Clip {
            deck: 0,
            media: MediaRef {
                track_id: TrackId(Digest::of_bytes(b"x")),
                path: None,
            },
            trim_db: 0.0,
            warp: WarpMap {
                anchors: vec![
                    WarpAnchor::new(0, 0.0),
                    WarpAnchor::new(100, 100.0),
                    WarpAnchor::jump(200, 200.0, 100.0),
                    WarpAnchor::new(300, 200.0),
                    WarpAnchor::new(400, 300.0),
                ],
            },
            lanes: DeckLanes::default(),
            sources: None,
        };
        assert_eq!(
            warp(&clip, 100.0),
            vec![[0.0, 0.0], [2.0, 2.0], [2.0, 1.0], [4.0, 3.0]]
        );
    }
}

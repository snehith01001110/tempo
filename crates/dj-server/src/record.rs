//! Transition records (ADR 0027): every transition played gets an id and one line in
//! `transitions.jsonl` saying exactly what the DJ did, why, and which build did it, so that a
//! rating can be tied to it and the transition can be rendered again later.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use dj_core::analysis::MixPoint;
use dj_core::ids::TrackId;
use dj_core::timeline::Timeline;
use dj_core::transition::{ClipRole, TemplateKind, TransitionSpec};
use dj_planner::CostParts;

/// File in the state directory that holds the records, one JSON object a line.
pub const TRANSITIONS_FILE: &str = "transitions.jsonl";

/// Why a transition happened.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    /// The DJ's own choice (including bridge tracks it routed in for a request).
    #[default]
    Planned,
    /// The host pressed Skip.
    Skip,
    /// The host pressed Skip again: the pending skip was moved sooner.
    Sooner,
    /// A `play_next` or `play_soon` request named this song.
    Request,
    /// The host steered the choice (take, veto, technique).
    Nudge,
    /// The output was silent too long and the dead-air guard skipped.
    DeadAir,
}

/// A transition's identity: `"<session_id>:<n>"`, `n` counting the set's transitions in play
/// order from 1, and a hash of its recipe (its [`TransitionSpec`]). A planned transition keeps
/// its id while its content may change; `(id, recipe)` names exactly what was shown or rated.
pub fn transition_id(session_id: &str, number: u64) -> String {
    format!("{session_id}:{number}")
}

/// A short, stable hash of a transition's recipe (FNV-1a over its JSON), 16 hex digits.
pub fn recipe(spec: &TransitionSpec) -> String {
    let text = serde_json::to_string(spec).unwrap_or_default();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A track as a record names it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RecordTrack {
    /// Content hash.
    pub id: String,
    /// File name without extension.
    pub name: String,
    /// Title tag.
    pub title: Option<String>,
    /// Artist tag.
    pub artist: Option<String>,
    /// Global tempo, if it has a grid.
    pub bpm: Option<f64>,
    /// Key, if tonal (for example `Am`).
    pub key: Option<String>,
    /// How sure the key detector was, 0 to 1.
    pub key_confidence: Option<f32>,
    /// The key's code: Open Key (`1m`), or a number-and-letter code (`8A`) in records
    /// written before ADR 0041, read from the field's old name.
    #[serde(default, alias = "camelot")]
    pub key_code: Option<String>,
    /// Length of its audio, seconds.
    pub duration_s: f64,
}

/// Which build made a transition.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// Git commit of the binary (`-dirty` with local changes), or `unknown`.
    pub commit: String,
    /// `dj_planner::PLANNER_VERSION`.
    pub planner_version: u32,
    /// Analyzer version of the outgoing track's analysis.
    pub analyzer_version: Option<u32>,
    /// Beat tracker id of the outgoing track's analysis.
    pub beat_tracker: Option<String>,
    /// Key detector id of the outgoing track's analysis.
    pub key_detector: Option<String>,
    /// Fingerprint of the analysis settings.
    pub analysis_fingerprint: Option<String>,
    /// Digest of the planner settings.
    pub planner_config: String,
}

/// What the planner was looking at when it chose, so the choice can be made again (FB-07).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Situation {
    /// Tracks played before the outgoing one, oldest first (the outgoing one is not included).
    pub played: Vec<TrackId>,
    /// Position of the incoming track in the set (0 is the first track).
    pub position: usize,
    /// Tracks the planner had.
    pub set_length: usize,
    /// Pitch shift the outgoing track played with.
    pub outgoing_pitch: i8,
    /// Outgoing track's time from which it was free (its own entry was over), seconds.
    pub outgoing_free_from_s: f64,
    /// For a skip: the window of the outgoing track's time it had to leave in, seconds.
    #[serde(default)]
    pub skip_window: Option<(f64, f64)>,
    /// The techniques of the transitions just before, oldest first (variety, TX-03). Empty in
    /// records written before.
    #[serde(default)]
    pub recent: Vec<dj_planner::RecentTechnique>,
    /// The set's seed near-equal options were chosen by (TX-03). Absent in records written
    /// before.
    #[serde(default)]
    pub seed: Option<u64>,
}

/// A song the DJ compared for a slot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The song.
    pub track: TrackId,
    /// The technique it would have been mixed in with.
    pub template: TemplateKind,
    /// Its step cost.
    pub cost: f64,
    /// The cost by part.
    pub parts: CostParts,
    /// The cheapest look-ahead path through it, if one survived.
    pub path_cost: Option<f64>,
    /// It is the one chosen.
    pub chosen: bool,
}

/// The planner's prediction of the mix (TR-09).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Predicted {
    /// Predicted hole, LU.
    pub hole_lu: f64,
    /// Predicted jump, dB.
    pub jump_db: f64,
}

/// One line of `transitions.jsonl`: a transition as it started sounding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransitionRecord {
    /// Always `"transition"` (other lines, such as measurements, have their own kind).
    pub kind: String,
    /// Transition id.
    pub id: String,
    /// Recipe hash.
    pub recipe: String,
    /// Wall-clock time the record was written, milliseconds since the Unix epoch (UTC).
    pub at_unix_ms: u64,
    /// The set.
    pub session_id: String,
    /// Outgoing track.
    pub from: RecordTrack,
    /// Incoming track.
    pub to: RecordTrack,
    /// What the planner chose.
    pub spec: TransitionSpec,
    /// Output time it starts, seconds.
    pub start_s: f64,
    /// Output time of its pivot, seconds.
    pub pivot_s: f64,
    /// Output time the outgoing track is out, seconds.
    pub outgoing_end_s: f64,
    /// Output time it ends (the incoming track alone), seconds.
    pub end_s: f64,
    /// The outgoing track's mix point at the exit, as its mix map describes it.
    pub exit_point: Option<MixPoint>,
    /// The incoming track's mix point at the entry.
    pub entry_point: Option<MixPoint>,
    /// Where the exit is, as a share of the outgoing track's length.
    pub exit_share: f64,
    /// Where the entry is, as a share of the incoming track's length.
    pub entry_share: f64,
    /// Pair cost of the step (lower is better).
    pub cost: f64,
    /// `cost` by part (HU-04).
    #[serde(default)]
    pub cost_parts: CostParts,
    /// The songs the DJ compared for this slot, best step cost first (empty when the song was
    /// not its own choice: a request, a skip target).
    #[serde(default)]
    pub shortlist: Vec<Candidate>,
    /// Rank (from 0) of the chosen song by step cost among all compared.
    #[serde(default)]
    pub chosen_rank: Option<usize>,
    /// The planner's prediction of the mix.
    pub predicted: Option<Predicted>,
    /// Why it happened.
    pub cause: Cause,
    /// It was shortened by Skip while it ran (known when the record was written).
    pub cut_short: bool,
    /// The style setting (TR-13); `null` until there is one.
    pub style: Option<f64>,
    /// What the planner was looking at.
    pub situation: Situation,
    /// Which build made it.
    pub build: BuildInfo,
    /// The transition's clips of the compiled timeline (outgoing, incoming, then any it
    /// added, EN-02) and the master lanes: enough to render the transition again exactly as
    /// it was played.
    pub timeline: Timeline,
    /// What each clip of `timeline` is to the transition, in the same order. Empty in records
    /// written before EN-02, which hold two clips, outgoing then incoming
    /// ([`TransitionRecord::roles`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub roles: Vec<ClipRole>,
    /// How it was settled before it played (TX-04): auditioned (the candidates rendered, their
    /// measured numbers, the repairs that made it) or, when absent, predicted. Absent in
    /// records before TX-04.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audition: Option<dj_planner::AuditionNote>,
}

impl TransitionRecord {
    /// What each clip of [`TransitionRecord::timeline`] is to the transition; a record written
    /// before EN-02 has its two clips, outgoing then incoming.
    pub fn roles(&self) -> Vec<ClipRole> {
        if self.roles.is_empty() {
            ClipRole::TWO_CLIPS
                .into_iter()
                .take(self.timeline.clips.len())
                .collect()
        } else {
            self.roles.clone()
        }
    }
}

/// What a record needs that the session does not know.
pub struct RecordContext<'a> {
    /// The set.
    pub session_id: &'a str,
    /// The binary's commit.
    pub commit: &'a str,
    /// Describes a track (names, tags).
    pub track: &'a dyn Fn(TrackId) -> RecordTrack,
    /// Wall-clock time, milliseconds since the Unix epoch.
    pub at_unix_ms: u64,
}

/// Milliseconds since the Unix epoch, now.
pub fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_name_the_set_and_the_count() {
        assert_eq!(transition_id("abc-1", 3), "abc-1:3");
    }

    /// Records written before EN-02 load with their two clips' roles; a record with added
    /// clips writes its roles, and one with only its two does not (ADR 0025).
    #[test]
    fn records_hold_their_clips_roles_and_old_ones_still_load() {
        let line = include_str!("../../dj-cli/tests/data/feedback-sample/transitions.jsonl")
            .lines()
            .next()
            .unwrap();
        let old: TransitionRecord = serde_json::from_str(line).unwrap();
        assert!(old.roles.is_empty());
        assert_eq!(old.roles(), ClipRole::TWO_CLIPS);
        assert!(!serde_json::to_string(&old).unwrap().contains("\"roles\""));
        let mut teased = old.clone();
        let tease = teased.timeline.clips[1].clone();
        teased.timeline.clips.push(tease);
        teased.roles = vec![ClipRole::Outgoing, ClipRole::Incoming, ClipRole::Tease];
        let text = serde_json::to_string(&teased).unwrap();
        assert!(text.contains(r#""roles":["outgoing","incoming","tease"]"#));
        let back: TransitionRecord = serde_json::from_str(&text).unwrap();
        assert_eq!(back, teased);
        assert_eq!(back.roles().len(), 3);
    }

    #[test]
    fn tracks_recorded_before_key_codes_were_renamed_still_load() {
        // Records before ADR 0041 named the field differently and wrote `8A`-style codes.
        let old = r#"{"id":"ab","name":"a","title":null,"artist":null,"bpm":124.0,"key":"Am",
            "key_confidence":1.0,"camelot":"8A","duration_s":60.0}"#;
        let t: RecordTrack = serde_json::from_str(old).unwrap();
        assert_eq!(t.key_code.as_deref(), Some("8A"));
        let new = serde_json::to_string(&t).unwrap();
        assert!(new.contains("\"key_code\":\"8A\""), "{new}");
        let back: RecordTrack = serde_json::from_str(&new).unwrap();
        assert_eq!(back, t);
    }
}

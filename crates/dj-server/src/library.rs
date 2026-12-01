//! The library as the API lists it (`GET /v1/library`).
//!
//! Built once at start-up from the planner's tracks: the library is read at start-up only
//! (ADR 0016), so the API answers from memory without asking the control loop.

use dj_core::analysis::MixCapability;
use dj_core::ids::TrackId;
use dj_core::music::CamelotLetter;
use dj_planner::{PlanTrack, Planner};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A playable track, with what its analysis says about it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryTrack {
    /// Content hash, hex. Commands accept it as the track.
    pub id: String,
    /// File name without extension. Commands accept it (or an unambiguous start of it).
    pub name: String,
    /// Title tag, if the file has one.
    pub title: Option<String>,
    /// Artist tag, if the file has one.
    pub artist: Option<String>,
    /// Length of the audio, in seconds.
    pub duration_s: f64,
    /// Global tempo. `null` when the track has no beat grid (beatless, or analysis failed).
    pub bpm: Option<f64>,
    /// Musical key such as `Am`. `null` for atonal or percussive tracks, or when analysis
    /// failed.
    pub key: Option<String>,
    /// The key's Camelot code such as `8A`, when the key is known.
    pub camelot: Option<String>,
    /// Overall energy, 0 to 1. `null` when analysis failed.
    pub energy: Option<f32>,
    /// What the planner may do with the track.
    pub capability: MixCapability,
}

/// `GET /v1/library`: every playable track, by name. Not paginated.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LibraryView {
    /// The set these tracks belong to (as in the status).
    pub session_id: String,
    /// The folder they come from; `null` before a folder is chosen.
    pub folder: Option<String>,
    /// Every playable track, ordered by name.
    pub tracks: Vec<LibraryTrack>,
}

/// Lists `tracks` as the planner sees them; `name` gives each track's display name.
pub fn library_tracks(
    tracks: &[PlanTrack],
    planner: &Planner,
    name: impl Fn(TrackId) -> String,
) -> Vec<LibraryTrack> {
    let mut out: Vec<LibraryTrack> = tracks
        .iter()
        .map(|t| {
            let a = t.analysis.as_deref();
            let key = a.and_then(|a| a.key.key);
            LibraryTrack {
                id: t.id.to_string(),
                name: name(t.id),
                title: a.and_then(|a| a.tags.title.clone()),
                artist: a.and_then(|a| a.tags.artist.clone()),
                duration_s: t.duration_s,
                bpm: a.and_then(|a| a.grid.as_ref()).map(|g| g.tempo.bpm),
                key: key.map(|k| k.to_string()),
                camelot: key.map(|k| {
                    let c = k.camelot();
                    let letter = match c.letter {
                        CamelotLetter::A => 'A',
                        CamelotLetter::B => 'B',
                    };
                    format!("{}{letter}", c.number)
                }),
                energy: a.map(|a| a.energy),
                capability: planner
                    .capability(t.id)
                    .unwrap_or(MixCapability::PlainCrossfadeOnly),
            }
        })
        .collect();
    out.sort_by(|x, y| x.name.cmp(&y.name).then_with(|| x.id.cmp(&y.id)));
    out
}

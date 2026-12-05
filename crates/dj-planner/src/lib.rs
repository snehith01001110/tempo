//! Set planning: what plays next and how it is mixed in, compiled to a `Timeline`.
//!
//! Pure and deterministic: no I/O, no clocks, no randomness, no hash-order dependence. The same
//! tracks, configuration, state and requests always give the same plan (ADR 0014).
//!
//! - [`Planner`] scores pairs (tempo, key, energy arc, transition quality) and sequences tracks
//!   by beam search; it applies `play_next` and `play_soon` requests.
//! - Templates (`TemplateKind`) turn a pair into a [`TransitionSpec`] in beats and bars.
//! - [`compile`] turns a [`SetPlan`] into warp maps and automation lanes in output samples.

pub mod audition;
mod clips;
mod clock;
mod compile;
mod harmony;
pub mod lanes;
mod links;
pub mod mashup;
mod predict;
mod sequence;
mod templates;
mod tempo;
mod track;

pub use audition::{AuditionNote, AuditionResult, Fault, Repair, Verdict};
pub use compile::{Compiled, PlacedTrack, PlacedTransition, compile};
pub use dj_core::transition::TransitionSpec;
pub use predict::Prediction;
pub use sequence::{
    CutShort, PREPARED_CACHE_TRACKS, Planner, RecentTechnique, Request, SetPlan, SetState,
    Shortlist, ShortlistEntry, Step, remember, seed_of,
};
pub use templates::CostParts;
pub use track::{AnalysisSource, Loaded, PlanTrack, capability_of, phrase_starts_of};

use dj_core::ids::TrackId;
use dj_core::timeline::TimelineError;

/// Version of what the planner plays. Bump it whenever planning, templates, prediction or
/// compilation change what is played for the same inputs, so feedback records (ADR 0027) say
/// which planner made each transition.
pub const PLANNER_VERSION: u32 = 14;

/// Planning errors.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    /// No tracks to plan with.
    #[error("no tracks to plan")]
    NoTracks,
    /// A request or plan names a track the planner does not have.
    #[error("unknown track {0}")]
    UnknownTrack(TrackId),
    /// A planned transition could not be compiled (its grids no longer cover it).
    #[error("transition {0} -> {1} cannot be compiled")]
    Infeasible(TrackId, TrackId),
    /// The compiled timeline failed validation (a planner bug).
    #[error("compiled timeline is invalid: {0}")]
    Timeline(TimelineError),
    /// A clip added to a transition breaks the rules of its role (EN-02).
    #[error("clip refused: {0}")]
    BadClip(String),
}

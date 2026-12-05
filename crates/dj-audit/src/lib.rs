//! The transition audit (M8, ADR 0022): render a planned set, render each track alone with the
//! same automation, and measure every transition against the scorecard, and the whole set
//! against the set scorecard (M10).
//!
//! The planner never touches audio; this crate does, after the fact, to check what the
//! planner decided. Its metric definitions are the ones the planner's predictions are judged
//! against.

pub mod audition;
pub mod causes;
pub mod library;
pub mod meter;
pub mod metrics;
pub mod report;
pub mod run;
pub mod seams;
pub mod set;
pub mod vocals;

pub use meter::{Curves, Meter};
pub use metrics::{Gates, Impact, Scorecard, TransitionMeasure};
pub use run::{
    Audit, AuditError, AuditExtras, AuditTrack, AuditTransition, LIMITER_HOLD_DB,
    LIMITER_HOLD_MAX_S, MeasuredTransition, audit, audit_with_stems, limiter_hold_s,
    score_transition, uses_stems,
};
pub use set::{SetGates, SetScorecard};

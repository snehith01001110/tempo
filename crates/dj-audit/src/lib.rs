//! The transition audit (M8, ADR 0022): render a planned set, render each track alone with the
//! same automation, and measure every transition against the scorecard.
//!
//! The planner never touches audio; this crate does, after the fact, to check what the
//! planner decided. Its metric definitions are the ones the planner's predictions are judged
//! against.

pub mod library;
pub mod meter;
pub mod metrics;
pub mod report;
pub mod run;

pub use meter::{Curves, Meter};
pub use metrics::{Gates, Scorecard, TransitionMeasure};
pub use run::{
    Audit, AuditError, AuditTrack, AuditTransition, MeasuredTransition, audit, score_transition,
};

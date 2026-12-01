//! Offline per-track analysis.
//!
//! Runs in the `dj analyze-worker` child process, never in the audio process. Each model-backed
//! stage sits behind a trait with a pure-DSP implementation, so the system builds, runs and
//! passes its tests with no model files present. Implemented in M1.

pub mod models;
pub mod traits;

pub use traits::*;

//! Offline per-track analysis.
//!
//! Runs in the `dj analyze-worker` child process, never in the audio process. Each model-backed
//! stage sits behind a trait with a pure-DSP implementation, so the system builds, runs and
//! passes its tests with no model files present.

pub mod activity;
mod bands;
pub mod character;
mod chroma;
pub mod decode;
mod describe;
pub mod events;
mod grid;
#[cfg(feature = "research-models")]
pub mod htdemucs;
pub mod key;
mod loudness;
mod mixmap;
pub mod models;
pub mod onset;
pub mod pipeline;
mod signal;
pub mod stem_layer;
mod structure;
mod tempo;
pub mod tracker;
pub mod traits;

pub use pipeline::{ANALYZER_VERSION, Analyzer, Diagnostics, ResolvedTracker, hash_file};
pub use traits::*;

pub use describe::add_vocal_activity;

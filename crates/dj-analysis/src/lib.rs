//! Offline per-track analysis.
//!
//! Runs in the `dj analyze-worker` child process, never in the audio process. Implemented in M1:
//! decode, loudness, beat grid, key, structure, per-section descriptors and cue candidates.

//! The audio engine.
//!
//! Knows no music theory: it follows warp maps and automation lanes from a `Timeline`. The same
//! code path renders offline (to WAV) and live. Implemented in M2 (offline) and M4 (live).

pub mod output;

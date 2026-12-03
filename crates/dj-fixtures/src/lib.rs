//! Synthetic audio fixtures with exact ground truth.
//!
//! Test support only. This crate must never become a dependency of the `dj` binary, and it
//! shares no code with the DSP and analysis it is used to test (its own oscillators, filters and
//! noise live in `synth`).
//!
//! Each fixture is a [`FixtureSpec`] in the [`catalog`]. [`render`] turns it into stereo audio
//! plus a [`GroundTruth`] that records every beat time (the start of each kick's attack),
//! bar and beat numbers, tempo, key, section boundaries, roles and energy. Rendering is
//! deterministic: the same spec always produces identical samples.
//!
//! Write fixtures to disk with `cargo run -p dj-fixtures --release -- <out-dir>`.

mod catalog;
mod io;
mod render;
mod spec;
mod synth;
mod tempo;
mod truth;

pub use catalog::{catalog, find, mp3_sources, songs};
pub use io::{WavFormat, WriteError, write_fixture, write_stems};
pub use render::{Rendered, render};
pub use spec::{
    DrumPattern, FixtureSpec, HatPattern, KickSound, Part, SectionSpec, Stop, Swing, TempoChange,
    TempoMap, Vocal, Wobble,
};
pub use truth::{GroundTruth, IntroKind, TruthBeat, TruthSection, TruthSpan};

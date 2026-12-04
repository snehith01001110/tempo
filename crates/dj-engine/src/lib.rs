//! The audio engine.
//!
//! Knows no music theory: it follows warp maps and automation lanes from a `Timeline`. The same
//! code path renders offline (to WAV, see [`offline`]) and live (M4).
//!
//! Signal flow per deck: source (bypass read, or the time-stretcher when the playback ratio is
//! not 1 or pitch is shifted, crossfaded over 20 ms) -> edge fade -> trim -> isolator EQ ->
//! HPF -> LPF -> fader -> echo send/return (the echo can hold) -> reverb send. From a
//! `varispeed` lane's first point the source is read directly at the lane's rate instead
//! (brake, spin-back). Decks sum into the master bus with the reverb's return and the riser
//! -> master gain -> true-peak limiter. Every parameter is slew-limited except the varispeed
//! rate, whose integral is the read position (ADR 0025).

pub mod adapt;
mod deck;
pub mod device;
pub mod engine;
mod lanes;
pub mod live;
pub mod media;
pub mod offline;
pub mod output;
mod reopen;
pub mod waveform;

pub use adapt::{
    DeviceAdapter, DeviceFormat, DeviceFormats, ReopenPacing, SupportedFormat, choose_format,
};
pub use deck::DeckTiming;
pub use device::CpalOutput;
pub use engine::{Engine, PreparedTimeline, prepare};
pub use live::{Controller, LiveStatus, Renderer, RingSource, live};
pub use media::{
    MediaLibrary, STEM_WINDOW_MARGIN_S, StemBuffers, StemSpan, StemWindow, TrackBuffer,
    merge_spans, stem_windows,
};
pub use offline::{
    DeckSink, FrameSink, RenderRange, Rendered, StemLoader, Swap, TrackLoader, WavSink, render,
    render_range, render_range_metered, render_range_tapped, render_range_tapped_with_stems,
    render_range_with_stems, render_windowed, timeline_length, write_wav,
};
pub use output::{AudioOutput, FrameSource, MockOutput, OutputError, OutputInfo, OutputStatus};

use dj_core::ids::TrackId;
use dj_core::timeline::TimelineError;

/// Engine errors. None of these can occur inside the render loop.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The timeline is malformed or violates the engine's limits.
    #[error("invalid timeline: {0}")]
    Timeline(TimelineError),
    /// The timeline's sample rate differs from the engine's.
    #[error("timeline is at {timeline} Hz but the engine runs at {engine} Hz")]
    SampleRate {
        /// Timeline rate.
        timeline: u32,
        /// Engine rate.
        engine: u32,
    },
    /// A clip's track is not loaded.
    #[error("track {0} is not loaded")]
    MissingMedia(TrackId),
    /// A track could not be loaded.
    #[error("loading media: {0}")]
    Load(String),
    /// Writing output failed.
    #[error("writing output: {0}")]
    Output(String),
}

//! Real-time-safe DSP for the render thread.
//!
//! Everything in this crate is usable on the real-time thread: no allocation after
//! construction, no locks, no syscalls, no logging, and no panics on valid input.
//!
//! Everything allocates in `new()` only.

pub mod dynamics;
pub mod effects;
#[allow(unsafe_code)]
mod ffi;
pub mod filters;
pub mod loudness;
pub mod stretch;

pub use dynamics::{Echo, EchoParams, Limiter, Smoother};
pub use effects::{Reverb, Riser};
pub use filters::{Biquad, Coefficients, Isolator, Svf};
pub use loudness::{MomentaryMeter, Reading, k_weighting};
pub use stretch::SignalsmithStretcher;

/// Time-stretching with pitch preservation, plus independent pitch shifting.
///
/// The playback ratio is set per call by the ratio of input to output block length. The engine
/// compensates [`input_latency`](Self::input_latency) plus
/// [`output_latency`](Self::output_latency) when following a warp map, and delays its bypass
/// path by the same amount so switching between paths is time-aligned.
///
/// Every method is real-time safe: no allocation, locking or I/O after construction.
/// Provisional until M2 implements it on `signalsmith-stretch`.
pub trait TimeStretcher: Send {
    /// Interleaved channel count.
    fn channels(&self) -> usize;

    /// Clears internal state.
    fn reset(&mut self);

    /// Frames between input and the centre of the stretch effect.
    fn input_latency(&self) -> usize;

    /// Frames between the centre of the stretch effect and the output.
    fn output_latency(&self) -> usize;

    /// Sets the pitch shift in semitones (0 = none).
    fn set_pitch_semitones(&mut self, semitones: f32);

    /// Feeds pre-roll input so the next `process` starts cleanly at a new position, without
    /// producing output. `playback_ratio` is the ratio about to be used.
    fn seek(&mut self, input: &[f32], playback_ratio: f64);

    /// Consumes all of `input` and fills all of `output` (both interleaved). The playback ratio
    /// for this block is `input frames / output frames`.
    fn process(&mut self, input: &[f32], output: &mut [f32]);

    /// Output frames between the stretcher's heavy periodic steps, counted from a
    /// [`TimeStretcher::reset`] (whose first output frame takes one); 0 when it has none (or
    /// spreads each step's work over the frames before it, as [`SignalsmithStretcher`] does).
    /// The engine staggers its decks by it, so their steps do not land in the same block.
    fn step_interval(&self) -> usize {
        0
    }
}

//! The audio output interface. Provisional until M4.
//!
//! The render thread runs ahead and writes into a lock-free ring; the output device's callback
//! only copies from that ring through a [`FrameSource`]. On underrun the source fades to
//! silence over a few milliseconds and counts an xrun; it never blocks.

/// Supplies interleaved frames to the device callback. Called on the real-time thread: no
/// allocation, locking, I/O or logging.
pub trait FrameSource: Send + 'static {
    /// Fills `out` (interleaved, `channels` per frame) completely. Frames the ring could not
    /// supply are faded to silence and counted as an underrun.
    fn fill(&mut self, out: &mut [f32]);
}

/// Format the device was opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputInfo {
    /// Device sample rate.
    pub sample_rate_hz: u32,
    /// Interleaved channels.
    pub channels: u16,
    /// Frames per device callback, if fixed.
    pub buffer_frames: Option<u32>,
}

/// Live counters, readable from any thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputStatus {
    /// Frames delivered to the device since start.
    pub frames_played: u64,
    /// Callbacks that could not be fully served.
    pub xruns: u64,
    /// The device disappeared and has not been reopened yet.
    pub device_lost: bool,
}

/// Why the output could not start or stop.
#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    /// No usable device.
    #[error("no output device available: {0}")]
    NoDevice(String),
    /// The device refused the stream.
    #[error("output stream error: {0}")]
    Stream(String),
}

/// An audio sink: CoreAudio via `cpal` live, or a mock driven by a virtual clock in tests and
/// `dj soak`. Implementations reopen a lost device on their own and keep pulling from the same
/// [`FrameSource`].
pub trait AudioOutput {
    /// Opens the device and starts pulling frames from `source`.
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError>;

    /// Stops pulling and releases the device.
    fn stop(&mut self) -> Result<(), OutputError>;

    /// Current counters.
    fn status(&self) -> OutputStatus;
}

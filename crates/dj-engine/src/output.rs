//! The audio output interface, a mock driven by a virtual clock, and CoreAudio via `cpal`.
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

    /// Housekeeping from the control thread: reopens a lost device. Call it every ~100 ms.
    fn maintain(&mut self) -> Result<(), OutputError> {
        Ok(())
    }
}

/// An output driven by a virtual clock: tests and `dj soak` call [`MockOutput::callback`]
/// where a device would call back.
pub struct MockOutput {
    info: OutputInfo,
    source: Option<Box<dyn FrameSource>>,
    buffer: Vec<f32>,
    frames_played: u64,
}

impl MockOutput {
    /// A stereo mock device with fixed callback size.
    pub fn new(sample_rate_hz: u32, buffer_frames: u32) -> Self {
        Self {
            info: OutputInfo {
                sample_rate_hz,
                channels: 2,
                buffer_frames: Some(buffer_frames),
            },
            source: None,
            buffer: vec![0.0; 2 * buffer_frames as usize],
            frames_played: 0,
        }
    }

    /// Frames per callback.
    pub fn buffer_frames(&self) -> usize {
        self.buffer.len() / 2
    }

    /// Runs one device callback and returns what it delivered (interleaved stereo). Silence
    /// before `start`.
    pub fn callback(&mut self) -> &[f32] {
        match &mut self.source {
            Some(source) => source.fill(&mut self.buffer),
            None => self.buffer.fill(0.0),
        }
        self.frames_played += self.buffer_frames() as u64;
        &self.buffer
    }
}

impl AudioOutput for MockOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        self.source = Some(source);
        Ok(self.info)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.source = None;
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        OutputStatus {
            frames_played: self.frames_played,
            xruns: 0,
            device_lost: false,
        }
    }
}

//! The audio output interface, a mock driven by a virtual clock, and CoreAudio via `cpal`.
//!
//! The render thread runs ahead and writes into a lock-free ring; the output device's callback
//! only copies from that ring through a [`FrameSource`]. On underrun the source fades to
//! silence over a few milliseconds and counts an xrun; it never blocks. Between the two sits a
//! [`DeviceAdapter`], which converts to the device's rate and channels when they differ from
//! the engine's (ADR 0044).

use std::time::{Duration, Instant};

use crate::adapt::{DeviceAdapter, DeviceFormats, ReopenPacing, SupportedFormat, choose_format};

/// Supplies interleaved frames to the device callback. Called on the real-time thread: no
/// allocation, locking, I/O or logging.
pub trait FrameSource: Send + 'static {
    /// Fills `out` (interleaved stereo at the engine's rate) completely. Frames the ring could
    /// not supply are faded to silence and counted as an underrun.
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
    /// The device runs at another rate than the engine: frames are resampled (ADR 0044).
    pub resampled: bool,
}

/// Live counters, readable from any thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutputStatus {
    /// Device frames delivered since start, at the device's rate(s).
    pub frames_played: u64,
    /// Callbacks that could not be fully served, or overloads the device reported.
    pub xruns: u64,
    /// The device disappeared and has not been reopened yet.
    pub device_lost: bool,
    /// The format the device is open at; `None` while it is closed.
    pub open: Option<OutputInfo>,
    /// Why the device could not be reopened, while it stays closed.
    pub error: Option<String>,
    /// Times the device was reopened after a loss or a change of output device.
    pub reopens: u64,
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
/// `dj soak`. Implementations open the device at a format it offers, convert from the engine's
/// rate when it differs (ADR 0044), reopen a lost or changed device on their own, and keep
/// pulling from the same [`FrameSource`].
pub trait AudioOutput {
    /// Opens the device and starts pulling frames from `source`.
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError>;

    /// Stops pulling and releases the device.
    fn stop(&mut self) -> Result<(), OutputError>;

    /// Current counters.
    fn status(&self) -> OutputStatus;

    /// Housekeeping from the control thread: reopens a lost or changed device. Call it every
    /// ~100 ms. `Ok(Some(info))` when the device was reopened at `info`; an error only when an
    /// attempt was made and failed (attempts are paced, ADR 0044).
    fn maintain(&mut self) -> Result<Option<OutputInfo>, OutputError> {
        Ok(None)
    }
}

/// An output driven by a virtual clock: tests and `dj soak` call [`MockOutput::callback`]
/// where a device would call back. It can stand for any device format, and for the system's
/// output device changing or disappearing mid-set.
pub struct MockOutput {
    engine_rate_hz: u32,
    /// What the system's output device offers now.
    device: DeviceFormats,
    buffer_frames: u32,
    fade_ms: f64,
    open: Option<OutputInfo>,
    adapter: Option<DeviceAdapter>,
    source: Option<Box<dyn FrameSource>>,
    buffer: Vec<f32>,
    frames_played: u64,
    /// The device was lost (closed) or changed (still open, fading out before the reopen).
    lost: bool,
    changed: bool,
    pacing: ReopenPacing,
    reopens: u64,
}

impl MockOutput {
    /// A stereo mock device at the engine's rate, with fixed callback size: frames pass straight
    /// through.
    pub fn new(sample_rate_hz: u32, buffer_frames: u32) -> Self {
        let device = DeviceFormats {
            current: Some((sample_rate_hz, 2)),
            supported: vec![SupportedFormat::at(sample_rate_hz, 2)],
        };
        Self::with_device(sample_rate_hz, device, buffer_frames)
    }

    /// A mock device that offers `device`, fed by an engine at `engine_rate_hz`.
    pub fn with_device(engine_rate_hz: u32, device: DeviceFormats, buffer_frames: u32) -> Self {
        Self {
            engine_rate_hz,
            device,
            buffer_frames,
            fade_ms: 3.0,
            open: None,
            adapter: None,
            source: None,
            buffer: vec![0.0; 2 * buffer_frames as usize],
            frames_played: 0,
            lost: false,
            changed: false,
            pacing: ReopenPacing::new(Duration::from_millis(500), Duration::from_secs(8)),
            reopens: 0,
        }
    }

    /// Fade length for a reopen (and the fade-out before one), in milliseconds.
    pub fn with_fade_ms(mut self, fade_ms: f64) -> Self {
        self.fade_ms = fade_ms;
        self
    }

    /// Frames per callback.
    pub fn buffer_frames(&self) -> usize {
        self.buffer_frames as usize
    }

    /// The format the device is open at.
    pub fn format(&self) -> Option<OutputInfo> {
        self.open
    }

    /// The system's output device changes to one offering `device` (CoreAudio reroutes the
    /// stream and reports a change): the open stream fades out, and the next
    /// [`AudioOutput::maintain`] reopens at the new device's format.
    pub fn switch_device(&mut self, device: DeviceFormats) {
        self.device = device;
        self.changed = true;
        self.pacing.hurry();
        if let Some(a) = self.adapter.as_mut() {
            a.fade_out();
        }
    }

    /// The device disappears: callbacks stop taking frames until a reopen succeeds.
    pub fn lose_device(&mut self) {
        self.lost = true;
        self.adapter = None;
        self.open = None;
    }

    /// Runs one device callback and returns what it delivered (interleaved, the open format's
    /// channels). Silence before `start` and while the device is closed.
    pub fn callback(&mut self) -> &[f32] {
        // Sized at open; a closed device plays (and counts) nothing.
        match (&mut self.source, &mut self.adapter) {
            (Some(source), Some(adapter)) if !self.lost => {
                adapter.fill(source.as_mut(), &mut self.buffer);
                self.frames_played += u64::from(self.buffer_frames);
            }
            _ => self.buffer.fill(0.0),
        }
        &self.buffer
    }

    fn open(&mut self, fade_in: bool) -> Result<OutputInfo, OutputError> {
        if self.device.current.is_none() && self.device.supported.is_empty() {
            return Err(OutputError::NoDevice("no default output device".into()));
        }
        let format = choose_format(self.engine_rate_hz, &self.device);
        if !self.device.supported.is_empty()
            && !self.device.supported.iter().any(|f| {
                f.channels == format.channels
                    && (f.min_rate_hz..=f.max_rate_hz).contains(&format.sample_rate_hz)
            })
        {
            return Err(OutputError::Stream(format!(
                "Sample rate {} Hz is not supported",
                format.sample_rate_hz
            )));
        }
        let adapter = DeviceAdapter::new(self.engine_rate_hz, format, self.fade_ms, fade_in)?;
        let info = OutputInfo {
            sample_rate_hz: format.sample_rate_hz,
            channels: format.channels,
            buffer_frames: Some(self.buffer_frames),
            resampled: adapter.resamples(),
        };
        self.buffer = vec![0.0; usize::from(format.channels) * self.buffer_frames as usize];
        self.adapter = Some(adapter);
        self.open = Some(info);
        self.lost = false;
        self.changed = false;
        Ok(info)
    }
}

impl AudioOutput for MockOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        self.source = Some(source);
        self.open(false)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.source = None;
        self.adapter = None;
        self.open = None;
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        OutputStatus {
            frames_played: self.frames_played,
            xruns: 0,
            device_lost: self.lost || self.open.is_none(),
            open: self.open,
            error: self.pacing.error().map(str::to_owned),
            reopens: self.reopens,
        }
    }

    fn maintain(&mut self) -> Result<Option<OutputInfo>, OutputError> {
        if self.source.is_none() {
            return Ok(None);
        }
        if self.changed && !self.lost {
            // The rerouted stream fades out first (a callback's worth at most), then closes.
            if self.adapter.as_ref().is_some_and(|a| !a.faded_out()) {
                return Ok(None);
            }
            self.lose_device();
        }
        if !self.lost {
            return Ok(None);
        }
        let now = Instant::now();
        if !self.pacing.due(now) {
            return Ok(None);
        }
        match self.open(true) {
            Ok(info) => {
                self.pacing.succeeded();
                self.reopens += 1;
                Ok(Some(info))
            }
            Err(e) => {
                self.pacing.failed(now, &e.to_string());
                Err(e)
            }
        }
    }
}

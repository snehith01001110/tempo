//! The audio output interface, a mock driven by a virtual clock, and CoreAudio via `cpal`.
//!
//! The render thread runs ahead and writes into a lock-free ring; the output device's callback
//! only copies from that ring through a [`FrameSource`]. On underrun the source fades to
//! silence over a few milliseconds and counts an xrun; it never blocks. Between the two sits a
//! [`DeviceAdapter`](crate::DeviceAdapter), which converts to the device's rate and channels
//! when they differ from the engine's (ADR 0044). The mock and CoreAudio share the decisions
//! that keep the device open; only the device differs.

use std::time::{Duration, Instant};

use dj_core::config::OutputConfig;

use crate::adapt::{DeviceFormat, DeviceFormats, SupportedFormat};
use crate::reopen::{
    DataCallback, DeviceBackend, DeviceEvent, DeviceOffer, EventCallback, ReopeningOutput,
};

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
/// where a device would call back. Its device is simulated the way CoreAudio behaves through
/// `cpal`, and it runs the same reopen logic as [`crate::CpalOutput`] (GW-06): it can stand for
/// any device format, and for the system's output device changing, disappearing, stalling,
/// refusing to open or being overloaded mid-set.
///
/// Time is the device's: each callback advances the clock by one buffer at the open rate (the
/// engine's while closed), so pacing and stall detection are deterministic.
pub struct MockOutput {
    inner: ReopeningOutput<SimulatedDevice>,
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

    /// A mock device that offers `device`, fed by an engine at `engine_rate_hz`, with the
    /// default output settings (`engine.output`).
    pub fn with_device(engine_rate_hz: u32, device: DeviceFormats, buffer_frames: u32) -> Self {
        Self::with_config(
            engine_rate_hz,
            device,
            &OutputConfig {
                device_buffer_frames: buffer_frames,
                ..OutputConfig::default()
            },
        )
    }

    /// A mock device that offers `device`, fed by an engine at `engine_rate_hz`, handled with
    /// `output` (fade length, reopen pacing, callback size) as the live process would.
    pub fn with_config(engine_rate_hz: u32, device: DeviceFormats, output: &OutputConfig) -> Self {
        let sim = SimulatedDevice::new(engine_rate_hz, device, output.device_buffer_frames);
        let now = sim.now();
        Self {
            inner: ReopeningOutput::new(sim, engine_rate_hz, output, now),
        }
    }

    /// Fade length for a reopen (and the fade-out before one), in milliseconds.
    pub fn with_fade_ms(mut self, fade_ms: f64) -> Self {
        self.inner.set_fade_ms(fade_ms);
        self
    }

    /// Frames per callback.
    pub fn buffer_frames(&self) -> usize {
        self.inner.backend().buffer_frames as usize
    }

    /// The format the device is open at.
    pub fn format(&self) -> Option<OutputInfo> {
        self.inner.format()
    }

    /// Device time since the mock was made: one buffer per callback.
    pub fn elapsed(&self) -> Duration {
        Duration::from_secs_f64(self.inner.backend().elapsed_s)
    }

    /// The system's output device changes to one offering `device`. With a stream playing,
    /// CoreAudio reroutes it and reports the change (the stream fades out and the next
    /// [`AudioOutput::maintain`] reopens at the new device's format); a `device` that offers
    /// nothing stands for no output device at all: the stream stops and reports itself lost.
    /// With no stream open nothing is reported: the output finds the new device when it next
    /// looks.
    pub fn switch_device(&mut self, device: DeviceFormats) {
        self.inner.backend_mut().switch(device);
    }

    /// The stream ends under the device, which stays the default: CoreAudio stops it and
    /// reports it lost (`StreamInvalidated`). Callbacks take nothing until a reopen succeeds.
    pub fn lose_device(&mut self) {
        self.inner.backend_mut().lose(None);
    }

    /// Another program sets the device to another format: CoreAudio stops the stream and
    /// reports it invalidated; the device now offers `device`.
    pub fn change_format(&mut self, device: DeviceFormats) {
        self.inner.backend_mut().lose(Some(device));
    }

    /// The device stops calling back without saying why.
    pub fn stall_device(&mut self) {
        self.inner.backend_mut().stall();
    }

    /// The next `attempts` streams fail to start, with `why`.
    pub fn refuse_opens(&mut self, attempts: u32, why: &str) {
        self.inner.backend_mut().refuse = (attempts > 0).then(|| (attempts, why.to_owned()));
    }

    /// The device reports an overload.
    pub fn overload(&mut self) {
        self.inner.backend_mut().report(DeviceEvent::Overload);
    }

    /// Runs one device callback and returns what it delivered (interleaved, the open format's
    /// channels). Silence before `start` and while no stream plays.
    pub fn callback(&mut self) -> &[f32] {
        self.inner.backend_mut().tick()
    }
}

impl AudioOutput for MockOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        let now = self.inner.backend().now();
        self.inner.start(source, now)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.inner.stop();
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        self.inner.status()
    }

    fn maintain(&mut self) -> Result<Option<OutputInfo>, OutputError> {
        let now = self.inner.backend().now();
        self.inner.maintain_at(now)
    }
}

/// One simulated stream.
struct SimStream {
    id: u64,
    data: DataCallback,
    events: EventCallback,
    /// Started, and not stopped by the device.
    running: bool,
}

/// The system's output as `cpal` shows it on CoreAudio, simulated: one default device (or
/// none), a stream on it that follows the default device (rerouted on a change), stops on a
/// loss, and is built only at a format the device offers.
pub(crate) struct SimulatedDevice {
    /// The default device: an id that changes with the device, and what it offers.
    device: Option<(u64, DeviceFormats)>,
    devices_made: u64,
    buffer_frames: u32,
    stream: Option<SimStream>,
    streams_made: u64,
    buffer: Vec<f32>,
    /// The rate time runs at: the open stream's, else the last one's.
    rate_hz: u32,
    origin: Instant,
    elapsed_s: f64,
    /// Starts left to refuse, and why.
    refuse: Option<(u32, String)>,
}

impl SimulatedDevice {
    fn new(engine_rate_hz: u32, device: DeviceFormats, buffer_frames: u32) -> Self {
        let mut sim = Self {
            device: None,
            devices_made: 0,
            buffer_frames,
            stream: None,
            streams_made: 0,
            buffer: vec![0.0; 2 * buffer_frames as usize],
            rate_hz: engine_rate_hz,
            origin: Instant::now(),
            elapsed_s: 0.0,
            refuse: None,
        };
        sim.set_device(device);
        sim
    }

    fn now(&self) -> Instant {
        self.origin + Duration::from_secs_f64(self.elapsed_s)
    }

    fn set_device(&mut self, device: DeviceFormats) {
        self.devices_made += 1;
        self.device = (device.current.is_some() || !device.supported.is_empty())
            .then_some((self.devices_made, device));
    }

    fn report(&mut self, event: DeviceEvent) {
        if let Some(s) = self.stream.as_mut().filter(|s| s.running) {
            (s.events)(event);
        }
    }

    fn switch(&mut self, device: DeviceFormats) {
        self.set_device(device);
        if self.device.is_some() {
            self.report(DeviceEvent::Changed);
        } else {
            self.report(DeviceEvent::Lost);
            self.stall();
        }
    }

    fn lose(&mut self, formats: Option<DeviceFormats>) {
        if let (Some(f), Some((_, offered))) = (formats, self.device.as_mut()) {
            *offered = f;
        }
        self.report(DeviceEvent::Lost);
        self.stall();
    }

    fn stall(&mut self) {
        if let Some(s) = self.stream.as_mut() {
            s.running = false;
        }
    }

    /// One callback's worth of device time; the stream's callback if it runs. Real-time code
    /// when a stream runs: allocates nothing.
    fn tick(&mut self) -> &[f32] {
        self.elapsed_s += f64::from(self.buffer_frames) / f64::from(self.rate_hz.max(1));
        match self.stream.as_mut() {
            Some(s) if s.running => (s.data)(&mut self.buffer),
            _ => self.buffer.fill(0.0),
        }
        &self.buffer
    }
}

impl DeviceBackend for SimulatedDevice {
    type Device = u64;
    type Stream = u64;

    fn default_device(&mut self) -> Option<u64> {
        self.device.as_ref().map(|(id, _)| *id)
    }

    fn offer(&mut self, device: &u64) -> DeviceOffer {
        let formats = match &self.device {
            Some((id, f)) if id == device => f.clone(),
            _ => DeviceFormats::default(),
        };
        DeviceOffer {
            formats,
            buffer_range: None,
            name: "the mock device".to_owned(),
        }
    }

    fn build(
        &mut self,
        device: &u64,
        format: DeviceFormat,
        _buffer_frames: Option<u32>,
        data: DataCallback,
        events: EventCallback,
    ) -> Result<u64, String> {
        let Some((id, offered)) = &self.device else {
            return Err("the device is gone".to_owned());
        };
        if id != device {
            return Err("the device is gone".to_owned());
        }
        // `cpal` sets the device's nominal rate and fails when it is not offered.
        if !offered.supported.is_empty()
            && !offered.supported.iter().any(|f| {
                f.channels == format.channels
                    && (f.min_rate_hz..=f.max_rate_hz).contains(&format.sample_rate_hz)
            })
        {
            return Err(format!(
                "Sample rate {} Hz is not supported",
                format.sample_rate_hz
            ));
        }
        self.streams_made += 1;
        self.buffer = vec![0.0; usize::from(format.channels) * self.buffer_frames as usize];
        self.rate_hz = format.sample_rate_hz;
        self.stream = Some(SimStream {
            id: self.streams_made,
            data,
            events,
            running: false,
        });
        Ok(self.streams_made)
    }

    fn play(&mut self, stream: &u64) -> Result<(), String> {
        if let Some((left, why)) = self.refuse.as_mut() {
            let why = why.clone();
            *left -= 1;
            if *left == 0 {
                self.refuse = None;
            }
            return Err(why);
        }
        match self.stream.as_mut().filter(|s| s.id == *stream) {
            Some(s) => {
                s.running = true;
                Ok(())
            }
            None => Err("no such stream".to_owned()),
        }
    }

    fn close(&mut self, stream: u64) {
        if self.stream.as_ref().is_some_and(|s| s.id == stream) {
            self.stream = None;
        }
    }
}

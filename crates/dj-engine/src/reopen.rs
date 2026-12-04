//! Keeping an output device open: what happens when it is lost, stalls, or the system's output
//! changes mid-set (ADR 0044).
//!
//! [`ReopeningOutput`] holds the decisions; a [`DeviceBackend`] does the opening. CoreAudio
//! through `cpal` is one backend ([`crate::device::CpalOutput`]); the simulated device behind
//! [`crate::MockOutput`] is the other, so the tests drive the same reopen logic the live process
//! runs (GW-06).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dj_core::config::OutputConfig;

use crate::adapt::{DeviceAdapter, DeviceFormat, DeviceFormats, ReopenPacing, choose_format};
use crate::output::{FrameSource, OutputError, OutputInfo, OutputStatus};

pub(crate) type SharedSource = Arc<Mutex<Box<dyn FrameSource>>>;

/// A stream whose callback has not run for this long is treated as lost.
pub(crate) const STALL: Duration = Duration::from_secs(2);
/// While a reopen waits, how often the system's output device is checked for a change.
pub(crate) const MOVE_CHECK: Duration = Duration::from_millis(250);
/// After a change of output device, the longest wait for the rerouted stream to fade out
/// before it is closed anyway.
pub(crate) const RETIRE_WAIT: Duration = Duration::from_millis(50);

/// What a stream's error callback reports, in the engine's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceEvent {
    /// The device was overloaded: counted as an xrun, never a reason to reopen.
    Overload,
    /// The system's output device changed; the stream was rerouted and still plays.
    Changed,
    /// The stream ended: the device went away, or its format changed under it.
    Lost,
    /// Nothing to act on.
    Ignored,
}

/// A stream's data callback: fills interleaved samples at the stream's format. Real-time code.
pub(crate) type DataCallback = Box<dyn FnMut(&mut [f32]) + Send + 'static>;
/// A stream's error callback.
pub(crate) type EventCallback = Box<dyn FnMut(DeviceEvent) + Send + 'static>;

/// What a device offers.
pub(crate) struct DeviceOffer {
    /// Its formats.
    pub(crate) formats: DeviceFormats,
    /// Its range of callback sizes, when it has one.
    pub(crate) buffer_range: Option<(u32, u32)>,
    /// Its name, for messages.
    pub(crate) name: String,
}

/// The system's output devices: CoreAudio, or a simulation.
pub(crate) trait DeviceBackend {
    /// One device; equal when it is the same device.
    type Device: Clone + PartialEq;
    /// An open stream; it plays until handed to [`DeviceBackend::close`].
    type Stream;

    /// The system's default output device, if there is one.
    fn default_device(&mut self) -> Option<Self::Device>;

    /// What `device` offers.
    fn offer(&mut self, device: &Self::Device) -> DeviceOffer;

    /// Builds a stream on `device` at `format`, asking for `buffer_frames` per callback (the
    /// device's own size with `None`). The stream is not started.
    fn build(
        &mut self,
        device: &Self::Device,
        format: DeviceFormat,
        buffer_frames: Option<u32>,
        data: DataCallback,
        events: EventCallback,
    ) -> Result<Self::Stream, String>;

    /// Starts a built stream.
    fn play(&mut self, stream: &Self::Stream) -> Result<(), String>;

    /// Stops and releases a stream (its callbacks are dropped on the calling thread).
    fn close(&mut self, stream: Self::Stream);
}

/// Counters that outlive each stream.
#[derive(Debug, Default)]
struct Counters {
    frames: AtomicU64,
    xruns: AtomicU64,
}

/// What one stream's callbacks report to the control thread.
#[derive(Debug, Default)]
struct StreamFlags {
    /// The device reported an error that ends the stream.
    lost: AtomicBool,
    /// The system's output device changed; CoreAudio rerouted the stream.
    changed: AtomicBool,
    /// The control thread asks the callback to fade out.
    retire: AtomicBool,
    /// The callback has faded out.
    retired: AtomicBool,
}

/// An output on the system's default device, opened at a format it offers, `f32`, that replaces
/// its stream when the device is lost, stalls, or the system's output device changes.
///
/// The engine's frames reach the device through a [`DeviceAdapter`], which resamples and maps
/// channels when the device's format is not the engine's (ADR 0044). The callback reaches the
/// frame source through `try_lock`, which never waits: the lock is only contended while a
/// stream is being replaced, and then the callback plays silence.
///
/// [`ReopeningOutput::maintain_at`] replaces the stream when the device reports itself lost,
/// when its callback has not run for [`STALL`], or when the system's output device changed
/// (after a short fade-out), at the new device's format. Failed attempts are paced by
/// [`ReopenPacing`]; while one waits, a new output device is retried at once (checked every
/// [`MOVE_CHECK`]).
pub(crate) struct ReopeningOutput<B: DeviceBackend> {
    backend: B,
    engine_rate_hz: u32,
    /// Frames per callback asked of the device.
    buffer_frames: u32,
    fade_ms: f64,
    stream: Option<(B::Stream, Arc<StreamFlags>)>,
    source: Option<SharedSource>,
    counters: Arc<Counters>,
    open: Option<OutputInfo>,
    pacing: ReopenPacing,
    reopens: u64,
    /// Frame count last seen and when it last moved.
    seen: (u64, Instant),
    /// When the fade-out before a reopen was asked for.
    retire_at: Option<Instant>,
    /// The device the last failed attempt used (`None`: there was none).
    failed_on: Option<B::Device>,
    /// When the system's output device was last checked for a change.
    move_checked: Instant,
}

impl<B: DeviceBackend> ReopeningOutput<B> {
    /// An output on `backend` for an engine at `engine_rate_hz`, asking for
    /// `output.device_buffer_frames` per callback (clamped to the device's range; the device's
    /// default when it refuses). `now` starts its clock.
    pub(crate) fn new(
        backend: B,
        engine_rate_hz: u32,
        output: &OutputConfig,
        now: Instant,
    ) -> Self {
        Self {
            backend,
            engine_rate_hz,
            buffer_frames: output.device_buffer_frames,
            fade_ms: output.underrun_fade_ms,
            stream: None,
            source: None,
            counters: Arc::new(Counters::default()),
            open: None,
            pacing: ReopenPacing::new(
                Duration::from_millis(u64::from(output.reopen_retry_ms)),
                Duration::from_millis(u64::from(output.reopen_retry_max_ms)),
            ),
            reopens: 0,
            seen: (0, now),
            retire_at: None,
            failed_on: None,
            move_checked: now,
        }
    }

    /// The backend.
    pub(crate) fn backend(&self) -> &B {
        &self.backend
    }

    /// The backend, to act on it (the simulation).
    pub(crate) fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Fade length for a reopen (and the fade-out before one), in milliseconds.
    pub(crate) fn set_fade_ms(&mut self, fade_ms: f64) {
        self.fade_ms = fade_ms;
    }

    /// The format the device is open at.
    pub(crate) fn format(&self) -> Option<OutputInfo> {
        self.open
    }

    fn close(&mut self) {
        // Dropping the stream drops its callback and adapter here, on the control thread.
        if let Some((stream, _)) = self.stream.take() {
            self.backend.close(stream);
        }
        self.open = None;
        self.retire_at = None;
    }

    fn open(&mut self, fade_in: bool, now: Instant) -> Result<OutputInfo, OutputError> {
        let Some(source) = self.source.clone() else {
            return Err(OutputError::Stream("not started".into()));
        };
        let Some(device) = self.backend.default_device() else {
            self.failed_on = None;
            return Err(OutputError::NoDevice("no default output device".into()));
        };
        self.failed_on = Some(device.clone());
        let offer = self.backend.offer(&device);
        let format = choose_format(self.engine_rate_hz, &offer.formats);
        let name = offer.name;
        // The device's range of callback sizes; asking outside it fails.
        let wanted = Some(match offer.buffer_range {
            Some((min, max)) => self.buffer_frames.clamp(min, max),
            None => self.buffer_frames,
        });
        let (fade_ms, engine_rate_hz) = (self.fade_ms, self.engine_rate_hz);
        let counters = Arc::clone(&self.counters);
        let build = |backend: &mut B,
                     buffer: Option<u32>|
         -> Result<(B::Stream, Arc<StreamFlags>, bool), String> {
            let adapter = DeviceAdapter::new(engine_rate_hz, format, fade_ms, fade_in)
                .map_err(|e| e.to_string())?;
            let resampled = adapter.resamples();
            let flags = Arc::new(StreamFlags::default());
            let stream = backend.build(
                &device,
                format,
                buffer,
                Box::new(callback(
                    adapter,
                    Arc::clone(&source),
                    Arc::clone(&flags),
                    Arc::clone(&counters),
                    format,
                )),
                Box::new(on_event(Arc::clone(&flags), Arc::clone(&counters))),
            )?;
            Ok((stream, flags, resampled))
        };
        // A device that refuses the size still plays, with its own.
        let ((stream, flags, resampled), buffer_frames) = match build(&mut self.backend, wanted) {
            Ok(s) => (s, wanted),
            Err(_) => (
                build(&mut self.backend, None).map_err(|e| {
                    OutputError::Stream(format!(
                        "{name} refused {} Hz, {} channels: {e}",
                        format.sample_rate_hz, format.channels
                    ))
                })?,
                None,
            ),
        };
        if let Err(e) = self.backend.play(&stream) {
            self.backend.close(stream);
            return Err(OutputError::Stream(format!("{name} would not start: {e}")));
        }
        self.stream = Some((stream, flags));
        self.seen = (self.counters.frames.load(Ordering::Acquire), now);
        self.failed_on = None;
        let info = OutputInfo {
            sample_rate_hz: format.sample_rate_hz,
            channels: format.channels,
            buffer_frames,
            resampled,
        };
        self.open = Some(info);
        Ok(info)
    }

    /// Whether the system's output device differs from the one the last attempt failed on.
    fn device_moved(&mut self) -> bool {
        let now = self.backend.default_device();
        match (&self.failed_on, now) {
            (Some(failed), Some(now)) => *failed != now,
            (None, Some(_)) => true,
            (_, None) => false,
        }
    }

    /// Opens the device and starts pulling frames from `source`.
    pub(crate) fn start(
        &mut self,
        source: Box<dyn FrameSource>,
        now: Instant,
    ) -> Result<OutputInfo, OutputError> {
        self.source = Some(Arc::new(Mutex::new(source)));
        self.open(false, now)
    }

    /// Stops pulling and releases the device.
    pub(crate) fn stop(&mut self) {
        self.close();
        self.source = None;
    }

    /// Current counters.
    pub(crate) fn status(&self) -> OutputStatus {
        let lost = self
            .stream
            .as_ref()
            .is_none_or(|(_, f)| f.lost.load(Ordering::Acquire));
        OutputStatus {
            frames_played: self.counters.frames.load(Ordering::Acquire),
            xruns: self.counters.xruns.load(Ordering::Acquire),
            device_lost: self.source.is_some() && lost,
            open: self.open,
            error: self.pacing.error().map(str::to_owned),
            reopens: self.reopens,
        }
    }

    /// Housekeeping from the control thread at `now` (see [`crate::AudioOutput::maintain`]).
    pub(crate) fn maintain_at(&mut self, now: Instant) -> Result<Option<OutputInfo>, OutputError> {
        if self.source.is_none() {
            return Ok(None);
        }
        if let Some((_, flags)) = &self.stream {
            let flags = Arc::clone(flags);
            let frames = self.counters.frames.load(Ordering::Acquire);
            if frames != self.seen.0 {
                self.seen = (frames, now);
            }
            let stalled = now.duration_since(self.seen.1) >= STALL;
            if flags.lost.load(Ordering::Acquire) || stalled {
                self.close();
            } else if flags.changed.load(Ordering::Acquire) {
                // Fade the rerouted stream out, then reopen at the new device's own format.
                let Some(asked) = self.retire_at else {
                    flags.retire.store(true, Ordering::Release);
                    self.retire_at = Some(now);
                    return Ok(None);
                };
                if !flags.retired.load(Ordering::Acquire) && now.duration_since(asked) < RETIRE_WAIT
                {
                    return Ok(None);
                }
                self.close();
                self.pacing.hurry();
            } else {
                return Ok(None);
            }
        }
        if !self.pacing.due(now) {
            if now.duration_since(self.move_checked) < MOVE_CHECK {
                return Ok(None);
            }
            self.move_checked = now;
            if !self.device_moved() {
                return Ok(None);
            }
            self.pacing.hurry();
        }
        match self.open(true, now) {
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

/// The device callback: real-time code. No allocation, lock wait, I/O or logging.
fn callback(
    mut adapter: DeviceAdapter,
    source: SharedSource,
    flags: Arc<StreamFlags>,
    counters: Arc<Counters>,
    format: DeviceFormat,
) -> impl FnMut(&mut [f32]) + Send + 'static {
    let channels = usize::from(format.channels.max(1));
    move |data: &mut [f32]| {
        if flags.retire.load(Ordering::Acquire) {
            adapter.fade_out();
        }
        match source.try_lock() {
            Ok(mut s) => adapter.fill(s.as_mut(), data),
            Err(_) => data.fill(0.0),
        }
        if adapter.faded_out() {
            flags.retired.store(true, Ordering::Release);
        }
        counters
            .frames
            .fetch_add((data.len() / channels) as u64, Ordering::AcqRel);
    }
}

/// The stream's error callback: overloads count as xruns, a change of the system's output
/// device asks for a reopen at the new device's format, a lost stream for a reopen.
fn on_event(
    flags: Arc<StreamFlags>,
    counters: Arc<Counters>,
) -> impl FnMut(DeviceEvent) + Send + 'static {
    move |event| match event {
        DeviceEvent::Overload => {
            counters.xruns.fetch_add(1, Ordering::AcqRel);
        }
        DeviceEvent::Changed => flags.changed.store(true, Ordering::Release),
        DeviceEvent::Lost => flags.lost.store(true, Ordering::Release),
        DeviceEvent::Ignored => {}
    }
}

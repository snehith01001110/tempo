//! CoreAudio output through `cpal`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use dj_core::config::OutputConfig;

use crate::adapt::{
    DeviceAdapter, DeviceFormat, DeviceFormats, ReopenPacing, SupportedFormat, choose_format,
};
use crate::output::{AudioOutput, FrameSource, OutputError, OutputInfo, OutputStatus};

type SharedSource = Arc<Mutex<Box<dyn FrameSource>>>;

/// A stream whose callback has not run for this long is treated as lost.
const STALL: Duration = Duration::from_secs(2);
/// While a reopen waits, how often the system's output device is checked for a change.
const MOVE_CHECK: Duration = Duration::from_millis(250);
/// After a change of output device, the longest wait for the rerouted stream to fade out
/// before it is closed anyway.
const RETIRE_WAIT: Duration = Duration::from_millis(50);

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

/// The system's default output device, opened at a format it offers, `f32`.
///
/// The engine's frames reach the device through a [`DeviceAdapter`], which resamples and maps
/// channels when the device's format is not the engine's (ADR 0044). The callback reaches the
/// frame source through `try_lock`, which never waits: the lock is only contended while a
/// stream is being replaced, and then the callback plays silence.
///
/// [`AudioOutput::maintain`] replaces the stream when the device is lost, stalls, or the
/// system's output device changes (after a short fade-out), at the new device's format. Failed
/// attempts are paced by [`ReopenPacing`].
pub struct CpalOutput {
    engine_rate_hz: u32,
    /// Frames per callback asked of the device.
    buffer_frames: u32,
    fade_ms: f64,
    stream: Option<(cpal::Stream, Arc<StreamFlags>)>,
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
    failed_on: Option<cpal::Device>,
    /// When the system's output device was last checked for a change.
    move_checked: Instant,
}

impl CpalOutput {
    /// An output for an engine at `engine_rate_hz` that will open the default device, asking
    /// for `output.device_buffer_frames` per callback (clamped to the device's range; the
    /// device's default when it refuses).
    pub fn new(engine_rate_hz: u32, output: &OutputConfig) -> Self {
        Self {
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
            seen: (0, Instant::now()),
            retire_at: None,
            failed_on: None,
            move_checked: Instant::now(),
        }
    }

    fn close(&mut self) {
        // Dropping the stream drops its callback and adapter here, on the control thread.
        self.stream = None;
        self.open = None;
        self.retire_at = None;
    }

    fn open(&mut self, fade_in: bool) -> Result<OutputInfo, OutputError> {
        let Some(source) = self.source.clone() else {
            return Err(OutputError::Stream("not started".into()));
        };
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            self.failed_on = None;
            return Err(OutputError::NoDevice("no default output device".into()));
        };
        self.failed_on = Some(device.clone());
        let (offered, buffer_range) = formats(&device);
        let format = choose_format(self.engine_rate_hz, &offered);
        let name = device
            .description()
            .map(|d| d.name().to_owned())
            .unwrap_or_else(|_| "the output device".to_owned());
        // The device's range of callback sizes; asking outside it fails.
        let wanted = Some(match buffer_range {
            Some((min, max)) => self.buffer_frames.clamp(min, max),
            None => self.buffer_frames,
        });
        let fade_ms = self.fade_ms;
        let (engine_rate_hz, counters) = (self.engine_rate_hz, Arc::clone(&self.counters));
        let build =
            |buffer: Option<u32>| -> Result<(cpal::Stream, Arc<StreamFlags>, bool), String> {
                let adapter = DeviceAdapter::new(engine_rate_hz, format, fade_ms, fade_in)
                    .map_err(|e| e.to_string())?;
                let resampled = adapter.resamples();
                let flags = Arc::new(StreamFlags::default());
                let config = cpal::StreamConfig {
                    channels: format.channels,
                    sample_rate: format.sample_rate_hz,
                    buffer_size: buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
                };
                let stream = device
                    .build_output_stream::<f32, _, _>(
                        config,
                        callback(
                            adapter,
                            Arc::clone(&source),
                            Arc::clone(&flags),
                            Arc::clone(&counters),
                            format,
                        ),
                        on_error(Arc::clone(&flags), Arc::clone(&counters)),
                        None,
                    )
                    .map_err(|e| e.to_string())?;
                Ok((stream, flags, resampled))
            };
        // A device that refuses the size still plays, with its own.
        let ((stream, flags, resampled), buffer_frames) = match build(wanted) {
            Ok(s) => (s, wanted),
            Err(_) => (
                build(None).map_err(|e| {
                    OutputError::Stream(format!(
                        "{name} refused {} Hz, {} channels: {e}",
                        format.sample_rate_hz, format.channels
                    ))
                })?,
                None,
            ),
        };
        stream
            .play()
            .map_err(|e| OutputError::Stream(format!("{name} would not start: {e}")))?;
        self.stream = Some((stream, flags));
        self.seen = (self.counters.frames.load(Ordering::Acquire), Instant::now());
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
    fn device_moved(&self) -> bool {
        let now = cpal::default_host().default_output_device();
        match (&self.failed_on, now) {
            (Some(failed), Some(now)) => *failed != now,
            (None, Some(_)) => true,
            (_, None) => false,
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
) -> impl FnMut(&mut [f32], &cpal::OutputCallbackInfo) + Send + 'static {
    let channels = usize::from(format.channels.max(1));
    move |data: &mut [f32], _| {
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
/// device asks for a reopen at the new device's format, anything else ends the stream.
fn on_error(
    flags: Arc<StreamFlags>,
    counters: Arc<Counters>,
) -> impl FnMut(cpal::Error) + Send + 'static {
    move |err: cpal::Error| match err.kind() {
        cpal::ErrorKind::Xrun => {
            counters.xruns.fetch_add(1, Ordering::AcqRel);
        }
        cpal::ErrorKind::DeviceChanged => flags.changed.store(true, Ordering::Release),
        cpal::ErrorKind::RealtimeDenied => {}
        _ => flags.lost.store(true, Ordering::Release),
    }
}

/// What `device` offers, and its range of callback sizes.
fn formats(device: &cpal::Device) -> (DeviceFormats, Option<(u32, u32)>) {
    let default = device.default_output_config().ok();
    let buffer_range = match default.as_ref().map(|c| *c.buffer_size()) {
        Some(cpal::SupportedBufferSize::Range { min, max }) => Some((min, max)),
        _ => None,
    };
    let supported = device
        .supported_output_configs()
        .map(|configs| {
            configs
                .map(|c| SupportedFormat {
                    min_rate_hz: c.min_sample_rate(),
                    max_rate_hz: c.max_sample_rate(),
                    channels: c.channels(),
                })
                .collect()
        })
        .unwrap_or_default();
    let offered = DeviceFormats {
        current: default.map(|c| (c.sample_rate(), c.channels())),
        supported,
    };
    (offered, buffer_range)
}

impl AudioOutput for CpalOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        self.source = Some(Arc::new(Mutex::new(source)));
        self.open(false)
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.close();
        Ok(())
    }

    fn status(&self) -> OutputStatus {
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

    fn maintain(&mut self) -> Result<Option<OutputInfo>, OutputError> {
        if self.source.is_none() {
            return Ok(None);
        }
        let now = Instant::now();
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

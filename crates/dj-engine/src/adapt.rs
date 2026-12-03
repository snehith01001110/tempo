//! The device side of the output (ADR 0044): the format a device is opened at, the converter
//! from the engine's stereo frames at its own rate to the device's rate and channels, and the
//! pacing of reopen attempts.
//!
//! The engine renders at `engine.sample_rate_hz` whatever the device runs at, so offline and live
//! renders stay the same sample for sample. A device that offers the engine's rate is opened at
//! it and the frames pass straight through; any other device is opened at a rate it offers and
//! the frames are resampled in the device callback.

use std::time::{Duration, Instant};

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::output::{FrameSource, OutputError};

/// Device frames per resampler chunk, at least. Sets the converter's added latency (about a
/// chunk plus the filter's delay, 11 to 32 ms) and the sharpness of its anti-aliasing filter,
/// whose transition band narrows as the chunk grows.
const RESAMPLE_CHUNK: usize = 512;
/// Stereo frames pulled at once when the rate matches but the frames are mapped or faded.
const PASS_CHUNK: usize = 256;

/// One configuration a device offers: an inclusive range of rates at a channel count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SupportedFormat {
    /// Lowest rate of the range, Hz.
    pub min_rate_hz: u32,
    /// Highest rate of the range, Hz (equal to the lowest for a discrete rate).
    pub max_rate_hz: u32,
    /// Channels at these rates.
    pub channels: u16,
}

impl SupportedFormat {
    /// A discrete rate.
    pub fn at(rate_hz: u32, channels: u16) -> Self {
        Self {
            min_rate_hz: rate_hz,
            max_rate_hz: rate_hz,
            channels,
        }
    }

    fn holds(&self, rate_hz: u32) -> bool {
        (self.min_rate_hz..=self.max_rate_hz).contains(&rate_hz)
    }
}

/// What a device says it can do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceFormats {
    /// The rate and channel count the device runs at now, when it says.
    pub current: Option<(u32, u16)>,
    /// Every configuration it offers; empty when it does not say.
    pub supported: Vec<SupportedFormat>,
}

/// The rate and channel count a device is opened at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Device rate, Hz.
    pub sample_rate_hz: u32,
    /// Interleaved channels.
    pub channels: u16,
}

/// The format to open a device at.
///
/// The rate: the engine's when the device offers it (no conversion, as before ADR 0044); else
/// the rate the device runs at now; else the offered rate nearest the engine's (the higher on a
/// tie). The channels: two when the device offers two at that rate; else the count it runs at
/// now; else the most it offers at that rate. A device that says nothing is asked for the
/// engine's rate in stereo and may refuse.
pub fn choose_format(engine_rate_hz: u32, offered: &DeviceFormats) -> DeviceFormat {
    let supported: Vec<SupportedFormat> = offered
        .supported
        .iter()
        .copied()
        .filter(|f| f.channels > 0 && f.max_rate_hz > 0 && f.min_rate_hz <= f.max_rate_hz)
        .collect();
    let current = offered.current.filter(|&(rate, ch)| rate > 0 && ch > 0);
    let offers = |rate: u32| supported.iter().any(|f| f.holds(rate));
    let sample_rate_hz = if supported.is_empty() {
        current.map_or(engine_rate_hz, |(rate, _)| rate)
    } else if offers(engine_rate_hz) {
        engine_rate_hz
    } else if let Some((rate, _)) = current.filter(|&(r, _)| offers(r)) {
        rate
    } else {
        supported
            .iter()
            .map(|f| engine_rate_hz.clamp(f.min_rate_hz, f.max_rate_hz))
            .min_by_key(|&r| (r.abs_diff(engine_rate_hz), std::cmp::Reverse(r)))
            .unwrap_or(engine_rate_hz)
    };
    let at_rate: Vec<u16> = supported
        .iter()
        .filter(|f| f.holds(sample_rate_hz))
        .map(|f| f.channels)
        .collect();
    let channels = if at_rate.contains(&2) || (at_rate.is_empty() && current.is_none()) {
        2
    } else if let Some((_, ch)) =
        current.filter(|&(_, ch)| at_rate.is_empty() || at_rate.contains(&ch))
    {
        ch
    } else {
        at_rate.iter().copied().max().unwrap_or(2)
    };
    DeviceFormat {
        sample_rate_hz,
        channels,
    }
}

/// Converts the engine's interleaved stereo frames to the device's rate and channels, inside
/// the device callback. Everything is allocated in [`DeviceAdapter::new`];
/// [`DeviceAdapter::fill`] allocates nothing, takes no lock and never fails: a resampler error
/// plays silence.
///
/// Channels: one channel gets the mean of left and right; more than two get left and right on
/// the first two and silence on the rest.
pub struct DeviceAdapter {
    channels: usize,
    /// Same rate, stereo, not fading: frames go straight to the device.
    direct: bool,
    resampler: Option<Fft<f32>>,
    /// Engine frames for the resampler (interleaved stereo).
    input: Vec<f32>,
    /// Frames ready for the device (interleaved stereo, device rate).
    ready: Vec<f32>,
    /// Next ready frame, and ready frames held.
    pos: usize,
    len: usize,
    /// Fade-in frames left, and the fade's length (engine frames: the fade is applied before
    /// the resampler, so that the music's abrupt restart never reaches it unfaded).
    fade_in_left: u32,
    fade_in_len: u32,
    /// Fade-out frames left once a fade-out was asked for (device frames); at zero the adapter
    /// plays silence and takes nothing more from the source.
    fade_out_left: Option<u32>,
    fade_out_len: u32,
}

impl DeviceAdapter {
    /// An adapter from the engine's rate to `device`. With `fade_in`, the music ramps up from
    /// silence over `fade_ms`, for a device opened in the middle of it; a fade-out asked for
    /// with [`DeviceAdapter::fade_out`] lasts `fade_ms` too.
    pub fn new(
        engine_rate_hz: u32,
        device: DeviceFormat,
        fade_ms: f64,
        fade_in: bool,
    ) -> Result<Self, OutputError> {
        if device.channels == 0 || device.sample_rate_hz == 0 || engine_rate_hz == 0 {
            return Err(OutputError::Stream(format!(
                "unusable format: {} Hz, {} channels",
                device.sample_rate_hz, device.channels
            )));
        }
        let (resampler, input, ready) = if device.sample_rate_hz == engine_rate_hz {
            (None, Vec::new(), vec![0.0; 2 * PASS_CHUNK])
        } else {
            // Engine frames per chunk, so that a chunk holds at least `RESAMPLE_CHUNK` device frames.
            let chunk =
                RESAMPLE_CHUNK * (engine_rate_hz.div_ceil(device.sample_rate_hz) as usize).max(1);
            let resampler = Fft::<f32>::new(
                engine_rate_hz as usize,
                device.sample_rate_hz as usize,
                chunk,
                2,
                FixedSync::Both,
            )
            .map_err(|e| OutputError::Stream(format!("resampler: {e}")))?;
            let input = vec![0.0; 2 * resampler.input_frames_max()];
            let ready = vec![0.0; 2 * resampler.output_frames_max()];
            (Some(resampler), input, ready)
        };
        let fade_in_len = frames_of(fade_ms, engine_rate_hz);
        Ok(Self {
            channels: usize::from(device.channels),
            direct: resampler.is_none() && device.channels == 2 && !fade_in,
            resampler,
            input,
            ready,
            pos: 0,
            len: 0,
            fade_in_left: if fade_in { fade_in_len } else { 0 },
            fade_in_len,
            fade_out_left: None,
            fade_out_len: frames_of(fade_ms, device.sample_rate_hz),
        })
    }

    /// Whether frames are resampled (the device runs at another rate than the engine).
    pub fn resamples(&self) -> bool {
        self.resampler.is_some()
    }

    /// Delay the converter adds, in device frames (0 when frames pass straight through).
    pub fn delay_frames(&self) -> usize {
        self.resampler
            .as_ref()
            .map_or(0, |r| r.output_delay() + r.output_frames_max())
    }

    /// Starts fading out; once faded the adapter plays silence and takes nothing more from the
    /// source, so the frames not yet heard stay in the ring for the next device. Real-time safe.
    pub fn fade_out(&mut self) {
        if self.fade_out_left.is_none() {
            self.fade_out_left = Some(self.fade_out_len);
            self.direct = false;
        }
    }

    /// Whether a fade-out has finished.
    pub fn faded_out(&self) -> bool {
        self.fade_out_left == Some(0)
    }

    /// Fills `out` (interleaved, the device's channels) with frames from `source`. Real-time
    /// safe.
    pub fn fill(&mut self, source: &mut dyn FrameSource, out: &mut [f32]) {
        if self.direct && self.pos == self.len {
            source.fill(out);
            return;
        }
        let ch = self.channels;
        let frames = out.len() / ch;
        let mut done = 0;
        while done < frames {
            if self.fade_out_left == Some(0) {
                out[done * ch..].fill(0.0);
                return;
            }
            if self.pos == self.len {
                self.refill(source);
            }
            let n = (self.len - self.pos).min(frames - done);
            for i in 0..n {
                let mut gain = 1.0f32;
                if let Some(left) = self.fade_out_left.as_mut() {
                    gain = *left as f32 / self.fade_out_len as f32;
                    *left = left.saturating_sub(1);
                }
                let l = self.ready[2 * (self.pos + i)] * gain;
                let r = self.ready[2 * (self.pos + i) + 1] * gain;
                let frame = &mut out[(done + i) * ch..(done + i + 1) * ch];
                if ch == 1 {
                    frame[0] = 0.5 * (l + r);
                } else {
                    frame[0] = l;
                    frame[1] = r;
                    frame[2..].fill(0.0);
                }
                if self.fade_out_left == Some(0) {
                    // Faded: the frames left over were never heard; drop them.
                    self.pos = self.len;
                    out[(done + i + 1) * ch..].fill(0.0);
                    return;
                }
            }
            self.pos += n;
            done += n;
        }
        out[frames * ch..].fill(0.0);
        if self.fade_in_left == 0
            && self.fade_out_left.is_none()
            && self.resampler.is_none()
            && ch == 2
        {
            self.direct = true;
        }
    }

    fn refill(&mut self, source: &mut dyn FrameSource) {
        self.pos = 0;
        let Some(resampler) = self.resampler.as_mut() else {
            source.fill(&mut self.ready);
            fade_in(&mut self.ready, &mut self.fade_in_left, self.fade_in_len);
            self.len = self.ready.len() / 2;
            return;
        };
        let frames_in = resampler.input_frames_next();
        let frames_out = resampler.output_frames_next();
        source.fill(&mut self.input[..2 * frames_in]);
        fade_in(
            &mut self.input[..2 * frames_in],
            &mut self.fade_in_left,
            self.fade_in_len,
        );
        let done = match (
            InterleavedSlice::new(&self.input[..2 * frames_in], 2, frames_in),
            InterleavedSlice::new_mut(&mut self.ready[..2 * frames_out], 2, frames_out),
        ) {
            (Ok(input), Ok(mut output)) => resampler
                .process_into_buffer(&input, &mut output, None)
                .ok()
                .map(|(_, n)| n),
            _ => None,
        };
        self.len = match done {
            Some(n) if n > 0 => n,
            // Audio first: a converter that fails plays silence rather than stopping the clock.
            _ => {
                self.ready[..2 * frames_out].fill(0.0);
                frames_out.max(1)
            }
        };
    }
}

/// Ramps interleaved stereo `frames` up from silence while `left` fade frames remain.
fn fade_in(frames: &mut [f32], left: &mut u32, len: u32) {
    for frame in frames.chunks_exact_mut(2) {
        if *left == 0 {
            return;
        }
        let gain = 1.0 - *left as f32 / len as f32;
        frame[0] *= gain;
        frame[1] *= gain;
        *left -= 1;
    }
}

/// Frames at `rate_hz` in `ms`, at least one.
pub(crate) fn frames_of(ms: f64, rate_hz: u32) -> u32 {
    (ms.max(0.0) / 1e3 * f64::from(rate_hz)).round().max(1.0) as u32
}

/// When to try reopening a lost device: soon after the loss, then at doubling intervals up to a
/// cap while it keeps failing, and at once when the system's output device changes (ADR 0044).
#[derive(Debug)]
pub struct ReopenPacing {
    first: Duration,
    max: Duration,
    wait: Duration,
    next: Option<Instant>,
    failures: u32,
    error: Option<String>,
}

impl ReopenPacing {
    /// First retry after `first`, then doubling up to `max`.
    pub fn new(first: Duration, max: Duration) -> Self {
        Self {
            first,
            max: max.max(first),
            wait: first,
            next: None,
            failures: 0,
            error: None,
        }
    }

    /// Whether an attempt is due at `now`.
    pub fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|t| now >= t)
    }

    /// Makes the next attempt due at once (the system's output device changed).
    pub fn hurry(&mut self) {
        self.next = None;
        self.wait = self.first;
    }

    /// An attempt at `now` failed. Returns whether this error differs from the previous one (so
    /// that it is worth logging).
    pub fn failed(&mut self, now: Instant, error: &str) -> bool {
        self.failures += 1;
        self.next = Some(now + self.wait);
        self.wait = (self.wait * 2).min(self.max);
        let new = self.error.as_deref() != Some(error);
        if new {
            self.error = Some(error.to_owned());
        }
        new
    }

    /// The device opened: start over.
    pub fn succeeded(&mut self) {
        self.next = None;
        self.wait = self.first;
        self.failures = 0;
        self.error = None;
    }

    /// Why the last attempt failed, while the device stays closed.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Failed attempts since the device was last open.
    pub fn failures(&self) -> u32 {
        self.failures
    }

    /// The wait before the next attempt after another failure.
    pub fn next_wait(&self) -> Duration {
        self.wait
    }
}

#[cfg(test)]
mod tests;

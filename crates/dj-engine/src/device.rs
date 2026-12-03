//! CoreAudio output through `cpal`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::output::{AudioOutput, FrameSource, OutputError, OutputInfo, OutputStatus};

type SharedSource = Arc<Mutex<Box<dyn FrameSource>>>;

/// The default output device at the engine's sample rate, stereo, `f32`.
///
/// The callback reaches the frame source through `try_lock`, which never waits: the lock is
/// only contended while a lost device is being reopened, and then the callback plays silence.
/// A lost device is reopened by [`AudioOutput::maintain`] every `reopen_retry`.
pub struct CpalOutput {
    sample_rate_hz: u32,
    /// Frames per callback asked of the device.
    buffer_frames: u32,
    reopen_retry: Duration,
    stream: Option<cpal::Stream>,
    source: Option<SharedSource>,
    lost: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
    last_attempt: Option<Instant>,
}

impl CpalOutput {
    /// An output that will open the default device at `sample_rate_hz`, asking for
    /// `buffer_frames` per callback (clamped to the device's range; the device's default when
    /// it refuses).
    pub fn new(sample_rate_hz: u32, buffer_frames: u32, reopen_retry: Duration) -> Self {
        Self {
            sample_rate_hz,
            buffer_frames,
            reopen_retry,
            stream: None,
            source: None,
            lost: Arc::new(AtomicBool::new(false)),
            frames: Arc::new(AtomicU64::new(0)),
            last_attempt: None,
        }
    }

    fn open(&mut self) -> Result<OutputInfo, OutputError> {
        let Some(source) = self.source.clone() else {
            return Err(OutputError::Stream("not started".into()));
        };
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| OutputError::NoDevice("no default output device".into()))?;
        // The device's range of callback sizes; asking outside it fails.
        let wanted = match device.default_output_config().map(|c| *c.buffer_size()) {
            Ok(cpal::SupportedBufferSize::Range { min, max }) => {
                Some(self.buffer_frames.clamp(min, max))
            }
            _ => Some(self.buffer_frames),
        };
        let build = |buffer: Option<u32>| {
            let config = cpal::StreamConfig {
                channels: 2,
                sample_rate: self.sample_rate_hz,
                buffer_size: buffer.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
            };
            let source = Arc::clone(&source);
            let frames = Arc::clone(&self.frames);
            let lost = Arc::clone(&self.lost);
            device.build_output_stream::<f32, _, _>(
                config,
                move |data: &mut [f32], _| {
                    match source.try_lock() {
                        Ok(mut s) => s.fill(data),
                        Err(_) => data.fill(0.0),
                    }
                    frames.fetch_add((data.len() / 2) as u64, Ordering::AcqRel);
                },
                move |_err| lost.store(true, Ordering::Release),
                None,
            )
        };
        // A device that refuses the size still plays, with its own.
        let (stream, buffer_frames) = match build(wanted) {
            Ok(s) => (s, wanted),
            Err(_) => (
                build(None).map_err(|e| OutputError::Stream(e.to_string()))?,
                None,
            ),
        };
        stream
            .play()
            .map_err(|e| OutputError::Stream(e.to_string()))?;
        self.stream = Some(stream);
        self.lost.store(false, Ordering::Release);
        Ok(OutputInfo {
            sample_rate_hz: self.sample_rate_hz,
            channels: 2,
            buffer_frames,
        })
    }
}

impl AudioOutput for CpalOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        self.source = Some(Arc::new(Mutex::new(source)));
        self.open()
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.stream = None;
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        OutputStatus {
            frames_played: self.frames.load(Ordering::Acquire),
            xruns: 0,
            device_lost: self.lost.load(Ordering::Acquire),
        }
    }

    fn maintain(&mut self) -> Result<(), OutputError> {
        if !self.lost.load(Ordering::Acquire) {
            return Ok(());
        }
        if self
            .last_attempt
            .is_some_and(|t| t.elapsed() < self.reopen_retry)
        {
            return Ok(());
        }
        self.last_attempt = Some(Instant::now());
        self.stream = None;
        self.open().map(|_| ())
    }
}

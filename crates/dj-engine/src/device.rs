//! CoreAudio output through `cpal`.

use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use dj_core::config::OutputConfig;

use crate::adapt::{DeviceFormat, DeviceFormats, SupportedFormat};
use crate::output::{AudioOutput, FrameSource, OutputError, OutputInfo, OutputStatus};
use crate::reopen::{
    DataCallback, DeviceBackend, DeviceEvent, DeviceOffer, EventCallback, ReopeningOutput,
};

/// The system's default output device, opened at a format it offers, `f32`.
///
/// The engine's frames reach the device through a [`crate::DeviceAdapter`], which resamples and
/// maps channels when the device's format is not the engine's (ADR 0044).
/// [`AudioOutput::maintain`] replaces the stream when the device is lost, stalls, or the
/// system's output device changes (after a short fade-out), at the new device's format. Failed
/// attempts are paced by [`crate::ReopenPacing`]. The decisions are shared with
/// [`crate::MockOutput`], whose simulated device the tests drive (GW-06).
pub struct CpalOutput(ReopeningOutput<CpalBackend>);

impl CpalOutput {
    /// An output for an engine at `engine_rate_hz` that will open the default device, asking
    /// for `output.device_buffer_frames` per callback (clamped to the device's range; the
    /// device's default when it refuses).
    pub fn new(engine_rate_hz: u32, output: &OutputConfig) -> Self {
        Self(ReopeningOutput::new(
            CpalBackend,
            engine_rate_hz,
            output,
            Instant::now(),
        ))
    }
}

impl AudioOutput for CpalOutput {
    fn start(&mut self, source: Box<dyn FrameSource>) -> Result<OutputInfo, OutputError> {
        self.0.start(source, Instant::now())
    }

    fn stop(&mut self) -> Result<(), OutputError> {
        self.0.stop();
        Ok(())
    }

    fn status(&self) -> OutputStatus {
        self.0.status()
    }

    fn maintain(&mut self) -> Result<Option<OutputInfo>, OutputError> {
        self.0.maintain_at(Instant::now())
    }
}

/// CoreAudio's devices through `cpal`.
pub(crate) struct CpalBackend;

impl DeviceBackend for CpalBackend {
    type Device = cpal::Device;
    type Stream = cpal::Stream;

    fn default_device(&mut self) -> Option<cpal::Device> {
        cpal::default_host().default_output_device()
    }

    fn offer(&mut self, device: &cpal::Device) -> DeviceOffer {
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
        DeviceOffer {
            formats: DeviceFormats {
                current: default.map(|c| (c.sample_rate(), c.channels())),
                supported,
            },
            buffer_range,
            name: device
                .description()
                .map(|d| d.name().to_owned())
                .unwrap_or_else(|_| "the output device".to_owned()),
        }
    }

    fn build(
        &mut self,
        device: &cpal::Device,
        format: DeviceFormat,
        buffer_frames: Option<u32>,
        mut data: DataCallback,
        mut events: EventCallback,
    ) -> Result<cpal::Stream, String> {
        let config = cpal::StreamConfig {
            channels: format.channels,
            sample_rate: format.sample_rate_hz,
            buffer_size: buffer_frames.map_or(cpal::BufferSize::Default, cpal::BufferSize::Fixed),
        };
        device
            .build_output_stream::<f32, _, _>(
                config,
                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| data(out),
                move |err: cpal::Error| events(event_of(err.kind())),
                None,
            )
            .map_err(|e| e.to_string())
    }

    fn play(&mut self, stream: &cpal::Stream) -> Result<(), String> {
        stream.play().map_err(|e| e.to_string())
    }

    fn close(&mut self, stream: cpal::Stream) {
        drop(stream);
    }
}

/// What a `cpal` error means for the stream: overloads are xruns, a change of the system's
/// output device a reroute, real-time scheduling refused nothing, anything else the end of the
/// stream (`DeviceNotAvailable` when no device is left, `StreamInvalidated` when the device's
/// rate changed under it).
fn event_of(kind: cpal::ErrorKind) -> DeviceEvent {
    match kind {
        cpal::ErrorKind::Xrun => DeviceEvent::Overload,
        cpal::ErrorKind::DeviceChanged => DeviceEvent::Changed,
        cpal::ErrorKind::RealtimeDenied => DeviceEvent::Ignored,
        _ => DeviceEvent::Lost,
    }
}

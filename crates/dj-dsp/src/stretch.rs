//! The Signalsmith Stretch implementation of [`TimeStretcher`].

use signalsmith_stretch::Stretch;

use crate::TimeStretcher;

/// Signalsmith Stretch (MIT), stereo, default preset.
///
/// `process()` reuses buffers sized at construction, except one vector of spectral peaks that
/// grows the first few times a spectrum has more peaks than before. Construction therefore warms
/// the stretcher up with dense noise so that growth happens here, not on the render thread.
pub struct SignalsmithStretcher {
    inner: Stretch,
    channels: usize,
    /// See [`TimeStretcher::step_interval`].
    interval: usize,
}

impl SignalsmithStretcher {
    /// A stereo stretcher for `sample_rate`, warmed up.
    pub fn new(sample_rate: u32) -> Self {
        let mut inner = Stretch::preset_default(2, sample_rate);
        // Warm-up: white noise at several ratios and pitch shifts grows internal capacity.
        let block = 512;
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut noise = vec![0.0f32; 4 * block * 2];
        for s in &mut noise {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *s = ((state >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0;
        }
        let mut out = vec![0.0f32; block * 2];
        for semitones in [0.0f32, 1.0, -1.0] {
            inner.set_transpose_factor_semitones(semitones, None);
            for input_len in [block / 2, block, 2 * block, 4 * block] {
                for _ in 0..8 {
                    inner.process(&noise[..input_len * 2], &mut out);
                }
            }
        }
        inner.set_transpose_factor_semitones(0.0, None);
        inner.reset();
        // The default preset steps every 0.03 s of output (`presetDefault`: interval
        // `sampleRate * 0.03`, as an integer), the first at the first output after a reset.
        let interval = (sample_rate as f32 * 0.03) as usize;
        Self {
            inner,
            channels: 2,
            interval,
        }
    }
}

impl TimeStretcher for SignalsmithStretcher {
    fn channels(&self) -> usize {
        self.channels
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn input_latency(&self) -> usize {
        self.inner.input_latency()
    }

    fn output_latency(&self) -> usize {
        self.inner.output_latency()
    }

    fn set_pitch_semitones(&mut self, semitones: f32) {
        self.inner.set_transpose_factor_semitones(semitones, None);
    }

    fn seek(&mut self, input: &[f32], playback_ratio: f64) {
        self.inner.seek(input, playback_ratio);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) {
        self.inner.process(input, output);
    }

    fn step_interval(&self) -> usize {
        self.interval
    }
}

//! The Signalsmith Stretch implementation of [`TimeStretcher`].

use crate::TimeStretcher;
use crate::ffi::Stretch;

/// Signalsmith Stretch (MIT, vendored C++), stereo, default preset, computation split.
///
/// The stretcher's heavy work (an analysis and synthesis step every 30 ms of output) is spread
/// evenly over the 30 ms before it is needed, the library's split computation: each block
/// carries a share of a step instead of one block in every 11 carrying it all, so no block
/// waits on a whole step (M10; ADR 0038). It costs one interval (30 ms) more output latency,
/// which [`TimeStretcher::output_latency`] includes; the sound is the same algorithm's.
///
/// `process()` reuses buffers sized at construction, except one vector of spectral peaks that
/// grows the first few times a spectrum has more peaks than before. Construction therefore warms
/// the stretcher up with dense noise so that growth happens here, not on the render thread.
pub struct SignalsmithStretcher {
    inner: Stretch,
    channels: usize,
}

impl SignalsmithStretcher {
    /// A stereo stretcher for `sample_rate`, warmed up.
    pub fn new(sample_rate: u32) -> Self {
        let mut inner = Stretch::new(2, sample_rate, true);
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
            inner.set_transpose_semitones(semitones);
            for input_len in [block / 2, block, 2 * block, 4 * block] {
                for _ in 0..8 {
                    inner.process(&noise[..input_len * 2], &mut out);
                }
            }
        }
        inner.set_transpose_semitones(0.0);
        inner.reset();
        Self { inner, channels: 2 }
    }

    /// Output frames between the stretcher's analysis and synthesis steps (0.03 s for the
    /// default preset). Their work is spread over this many frames before each is due.
    pub fn interval(&self) -> usize {
        self.inner.interval()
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
        self.inner.set_transpose_semitones(semitones);
    }

    fn seek(&mut self, input: &[f32], playback_ratio: f64) {
        self.inner.seek(input, playback_ratio);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) {
        self.inner.process(input, output);
    }

    /// None: each step's work is spread over the interval before it.
    fn step_interval(&self) -> usize {
        0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Two seconds of a stereo test signal: partials, a tremolo and noise, so every band moves.
    fn signal(frames: usize) -> Vec<f32> {
        let mut state = 0x9E37_79B9u32;
        (0..frames)
            .flat_map(|i| {
                let t = i as f32 / 48_000.0;
                let tone = (t * 220.0 * std::f32::consts::TAU).sin() * 0.3
                    + (t * 663.0 * std::f32::consts::TAU).sin() * 0.2
                    + (t * 2_950.0 * std::f32::consts::TAU).sin() * 0.1;
                let am = 0.7 + 0.3 * (t * 3.0 * std::f32::consts::TAU).sin();
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let noise = (state as f32 / u32::MAX as f32 - 0.5) * 0.05;
                [tone * am + noise, tone * 0.8 - noise]
            })
            .collect()
    }

    /// Stretches `input` at 0.96 (and a semitone up from half way) in 128-frame output blocks.
    fn stretch(mut st: Stretch, input: &[f32], blocks: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; blocks * 128 * 2];
        let mut at = 0usize;
        for (b, o) in out.chunks_mut(256).enumerate() {
            if b == blocks / 2 {
                st.set_transpose_semitones(1.0);
            }
            // 0.96: 24 blocks of input for every 25 of output, spread evenly.
            let next = (b + 1) * 128 * 24 / 25;
            st.process(&input[2 * at..2 * next], o);
            at = next;
        }
        out
    }

    /// Split computation changes when the work is done, not what it computes: the split
    /// stretcher's output is the unsplit one's, one interval later.
    #[test]
    fn split_computation_is_the_same_output_one_interval_later() {
        let input = signal(4 * 48_000);
        let blocks = 600;
        let split = Stretch::new(2, 48_000, true);
        let plain = Stretch::new(2, 48_000, false);
        let interval = split.interval();
        assert_eq!(interval, 1_440);
        assert_eq!(split.output_latency(), plain.output_latency() + interval);
        let a = stretch(split, &input, blocks);
        let b = stretch(plain, &input, blocks);
        let (mut worst, mut energy) = (0.0f32, 0.0f32);
        for i in 0..(blocks * 128 - interval) * 2 {
            worst = worst.max((a[i + 2 * interval] - b[i]).abs());
            energy = energy.max(b[i].abs());
        }
        println!("largest difference {worst:e} against a peak of {energy}");
        assert!(energy > 0.1);
        assert!(worst <= 1e-5, "largest difference {worst:e}");
    }
}

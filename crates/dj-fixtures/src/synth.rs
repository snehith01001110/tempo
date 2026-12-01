//! Small, deterministic instruments. Self-contained on purpose: fixtures must not share code
//! with the DSP and analysis they are used to test.

use std::f64::consts::{PI, TAU};

use dj_core::stems::Stem;

use crate::spec::KickSound;

/// SplitMix64: tiny, fast and fully determined by its seed.
#[derive(Clone, Debug)]
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [-1, 1).
    pub(crate) fn bipolar(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

/// A stereo buffer that instruments add into, and one stereo buffer per stem: whatever is
/// added goes to the mix and to the stem `target` names, so the stems sum to the mix exactly.
pub(crate) struct Mix {
    pub(crate) sample_rate: f64,
    pub(crate) left: Vec<f32>,
    pub(crate) right: Vec<f32>,
    /// Per stem, in [`Stem::ALL`] order: (left, right).
    pub(crate) stems: [(Vec<f32>, Vec<f32>); 4],
    /// The stem instruments write to now.
    pub(crate) target: Stem,
}

impl Mix {
    pub(crate) fn new(sample_rate_hz: u32, frames: usize) -> Self {
        let buf = || (vec![0.0; frames], vec![0.0; frames]);
        Self {
            sample_rate: f64::from(sample_rate_hz),
            left: vec![0.0; frames],
            right: vec![0.0; frames],
            stems: [buf(), buf(), buf(), buf()],
            target: Stem::Other,
        }
    }

    fn stem_index(stem: Stem) -> usize {
        Stem::ALL.iter().position(|s| *s == stem).unwrap_or(3)
    }

    /// Applies `f(frame, sample)` to the mix and every stem alike (fades, normalization).
    pub(crate) fn map(&mut self, mut f: impl FnMut(usize, f32) -> f32) {
        let (left, right, stems) = (&mut self.left, &mut self.right, &mut self.stems);
        for ch in std::iter::once(left)
            .chain(std::iter::once(right))
            .chain(stems.iter_mut().flat_map(|(l, r)| [l, r]))
        {
            for (i, s) in ch.iter_mut().enumerate() {
                *s = f(i, *s);
            }
        }
    }

    /// First frame at or after `time_s`.
    pub(crate) fn frame_at(&self, time_s: f64) -> usize {
        (time_s * self.sample_rate).round().max(0.0) as usize
    }

    /// Adds `render(i)` (one value per frame, `i` counted from the onset) with constant pan.
    fn add(&mut self, start_s: f64, len_s: f64, pan: f32, mut render: impl FnMut(usize) -> f32) {
        let start = self.frame_at(start_s);
        let len = (len_s * self.sample_rate).ceil() as usize;
        let end = (start + len).min(self.left.len());
        // Constant-power pan, pan in -1..=1.
        let angle = (f64::from(pan) + 1.0) * PI / 4.0;
        let (gl, gr) = (angle.cos() as f32, angle.sin() as f32);
        let k = Self::stem_index(self.target);
        for (i, frame) in (start..end).enumerate() {
            let v = render(i);
            self.left[frame] += v * gl;
            self.right[frame] += v * gr;
            self.stems[k].0[frame] += v * gl;
            self.stems[k].1[frame] += v * gr;
        }
    }
}

/// Raised-cosine ramp from 0 to 1 over `len` samples.
fn ramp(i: usize, len: f64) -> f64 {
    if len <= 0.0 || i as f64 >= len {
        1.0
    } else {
        0.5 - 0.5 * (PI * i as f64 / len).cos()
    }
}

/// A kick: sine with a falling pitch sweep. Frame 0 is the onset (start of the attack ramp).
pub(crate) fn kick(mix: &mut Mix, rng: &mut Rng, at_s: f64, gain: f32, sound: KickSound) {
    let sr = mix.sample_rate;
    let attack = f64::from(sound.attack_ms) * 1e-3 * sr;
    let click_len = 0.0015 * sr;
    let mut prev_noise = 0.0f32;
    let mut noise: Vec<f32> = Vec::new();
    if sound.click {
        noise = (0..click_len as usize).map(|_| rng.bipolar()).collect();
    }
    mix.add(at_s, 0.5, 0.0, |i| {
        let t = i as f64 / sr;
        // Instantaneous frequency 48 Hz + 110 Hz * exp(-t / 30 ms), integrated analytically.
        let phase = TAU * (48.0 * t + 110.0 * 0.03 * (1.0 - (-t / 0.03).exp()));
        let body = phase.sin() * (-t / 0.25).exp() * ramp(i, attack);
        let mut v = (body * 0.9) as f32;
        if let Some(&n) = noise.get(i) {
            // First difference = crude high-pass: a bright, broadband click.
            let hp = n - prev_noise;
            prev_noise = n;
            v += 0.35 * hp * (1.0 - (i as f32 / click_len as f32));
        }
        v * gain
    });
}

/// A snare: band-limited noise plus a short tonal body.
pub(crate) fn snare(mix: &mut Mix, rng: &mut Rng, at_s: f64, gain: f32) {
    let sr = mix.sample_rate;
    let noise: Vec<f32> = (0..(0.3 * sr) as usize).map(|_| rng.bipolar()).collect();
    let (mut lp, mut prev) = (0.0f32, 0.0f32);
    mix.add(at_s, 0.3, 0.05, |i| {
        let t = i as f64 / sr;
        let n = noise.get(i).copied().unwrap_or(0.0);
        lp += 0.35 * (n - lp); // low-pass ~ 3 kHz
        let bp = lp - prev; // then high-pass: band-pass noise
        prev = lp;
        let env = (-t / 0.07).exp() * ramp(i, 0.0005 * sr);
        let tone = (TAU * 185.0 * t).sin() * (-t / 0.035).exp();
        ((f64::from(bp) * 1.6 * env + 0.35 * tone * ramp(i, 0.0005 * sr)) as f32) * gain
    });
}

/// A hi-hat: high-passed noise. `open` lengthens the decay.
pub(crate) fn hat(mix: &mut Mix, rng: &mut Rng, at_s: f64, gain: f32, open: bool) {
    let sr = mix.sample_rate;
    let (len, decay) = if open { (0.3, 0.09) } else { (0.06, 0.012) };
    let noise: Vec<f32> = (0..(len * sr) as usize + 1)
        .map(|_| rng.bipolar())
        .collect();
    let mut prev = 0.0f32;
    mix.add(at_s, len, 0.35, |i| {
        let t = i as f64 / sr;
        let n = noise.get(i).copied().unwrap_or(0.0);
        let hp = n - prev;
        prev = n;
        (f64::from(hp) * 0.25 * (-t / decay).exp()) as f32 * gain
    });
}

/// A crash cymbal: long, bright noise.
pub(crate) fn crash(mix: &mut Mix, rng: &mut Rng, at_s: f64, gain: f32) {
    let sr = mix.sample_rate;
    let noise: Vec<f32> = (0..(2.5 * sr) as usize + 1)
        .map(|_| rng.bipolar())
        .collect();
    let mut prev = 0.0f32;
    mix.add(at_s, 2.5, -0.3, |i| {
        let t = i as f64 / sr;
        let n = noise.get(i).copied().unwrap_or(0.0);
        let hp = n - prev;
        prev = n;
        (f64::from(hp) * 0.18 * (-t / 0.8).exp()) as f32 * gain
    });
}

/// A percussive tom-like hit: noise burst with a pitched body (no kick fundamental).
pub(crate) fn tom(mix: &mut Mix, rng: &mut Rng, at_s: f64, gain: f32, hz: f64) {
    let sr = mix.sample_rate;
    let noise: Vec<f32> = (0..(0.2 * sr) as usize + 1)
        .map(|_| rng.bipolar())
        .collect();
    mix.add(at_s, 0.2, -0.2, |i| {
        let t = i as f64 / sr;
        let n = f64::from(noise.get(i).copied().unwrap_or(0.0));
        // Inharmonic body (two non-octave partials) so it carries no pitch class.
        let body = (TAU * hz * t).sin() + 0.7 * (TAU * hz * 1.593 * t).sin();
        ((0.3 * n + 0.25 * body) * (-t / 0.05).exp()) as f32 * gain
    });
}

/// A band-limited wavetable oscillator shape (one period).
pub(crate) struct Wavetable {
    table: Vec<f32>,
}

const TABLE_LEN: usize = 4096;

impl Wavetable {
    /// Sum of `harmonics` partials with amplitude `1 / n^rolloff`.
    pub(crate) fn new(harmonics: u32, rolloff: f64) -> Self {
        let mut table = vec![0.0f32; TABLE_LEN];
        let mut peak = 0.0f32;
        for (i, slot) in table.iter_mut().enumerate() {
            let x = TAU * i as f64 / TABLE_LEN as f64;
            let v: f64 = (1..=harmonics)
                .map(|n| (f64::from(n) * x).sin() / f64::from(n).powf(rolloff))
                .sum();
            *slot = v as f32;
            peak = peak.max(slot.abs());
        }
        for slot in &mut table {
            *slot /= peak;
        }
        Self { table }
    }

    fn at(&self, phase: f64) -> f32 {
        let pos = phase.rem_euclid(1.0) * TABLE_LEN as f64;
        let i = pos as usize % TABLE_LEN;
        let frac = (pos - pos.floor()) as f32;
        let a = self.table[i];
        let b = self.table[(i + 1) % TABLE_LEN];
        a + (b - a) * frac
    }
}

/// A sustained note with attack/release ramps.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tone(
    mix: &mut Mix,
    table: &Wavetable,
    at_s: f64,
    len_s: f64,
    hz: f64,
    gain: f32,
    pan: f32,
    attack_s: f64,
    release_s: f64,
) {
    let sr = mix.sample_rate;
    let total = len_s + release_s;
    let attack = attack_s * sr;
    let hold = len_s * sr;
    let release = release_s * sr;
    mix.add(at_s, total, pan, |i| {
        let env = if (i as f64) < hold {
            ramp(i, attack)
        } else {
            let r = (i as f64 - hold) / release.max(1.0);
            (1.0 - r).max(0.0) * ramp(i, attack)
        };
        table.at(hz * i as f64 / sr) * (env as f32) * gain
    });
}

/// A vowel: three formant frequencies (Hz) and their relative gains.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vowel {
    formants: [(f64, f64); 3],
}

impl Vowel {
    /// "ah"
    pub(crate) const A: Vowel = Vowel {
        formants: [(800.0, 1.0), (1150.0, 0.5), (2900.0, 0.25)],
    };
    /// "eh"
    pub(crate) const E: Vowel = Vowel {
        formants: [(500.0, 1.0), (1750.0, 0.45), (2600.0, 0.2)],
    };
    /// "oh"
    pub(crate) const O: Vowel = Vowel {
        formants: [(450.0, 1.0), (800.0, 0.6), (2830.0, 0.15)],
    };
}

/// Two-pole resonator (band-pass) at `hz` with bandwidth `bw` Hz.
struct Resonator {
    a1: f64,
    a2: f64,
    gain: f64,
    y1: f64,
    y2: f64,
}

impl Resonator {
    fn new(hz: f64, bw: f64, sr: f64) -> Self {
        let r = (-PI * bw / sr).exp();
        Self {
            a1: 2.0 * r * (TAU * hz / sr).cos(),
            a2: -r * r,
            gain: 1.0 - r,
            y1: 0.0,
            y2: 0.0,
        }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.gain * x + self.a1 * self.y1 + self.a2 * self.y2;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// A sung syllable: a buzzy glottal source through three formant resonators, with vibrato
/// after the onset and short attack and release. Centred, as lead vocals are mixed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn vocal(
    mix: &mut Mix,
    source: &Wavetable,
    at_s: f64,
    len_s: f64,
    hz: f64,
    gain: f32,
    vowel: Vowel,
) {
    let sr = mix.sample_rate;
    let release_s = 0.06;
    let total = len_s + release_s;
    let attack = 0.025 * sr;
    let hold = len_s * sr;
    let release = release_s * sr;
    let mut formants: Vec<(Resonator, f64)> = vowel
        .formants
        .iter()
        .map(|&(f, g)| (Resonator::new(f, 80.0 + f * 0.06, sr), g))
        .collect();
    let mut phase = 0.0f64;
    mix.add(at_s, total, 0.0, |i| {
        let t = i as f64 / sr;
        // Vibrato: 5.5 Hz, ±25 cents, fading in after 150 ms.
        let depth = ((t - 0.15) / 0.2).clamp(0.0, 1.0) * 0.25 / 12.0;
        let f = hz * 2f64.powf(depth * (TAU * 5.5 * t).sin());
        phase += f / sr;
        let src = f64::from(source.at(phase));
        let v: f64 = formants.iter_mut().map(|(r, g)| *g * r.run(src)).sum();
        let env = if (i as f64) < hold {
            ramp(i, attack)
        } else {
            let r = (i as f64 - hold) / release.max(1.0);
            (1.0 - r).max(0.0) * ramp(i, attack)
        };
        (v * 6.0 * env) as f32 * gain
    });
}

/// Equal-tempered frequency of a MIDI note.
pub(crate) fn midi_hz(note: i32) -> f64 {
    440.0 * 2f64.powf(f64::from(note - 69) / 12.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rng_is_deterministic_and_bounded() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        for _ in 0..1000 {
            let x = a.bipolar();
            assert_eq!(x, b.bipolar());
            assert!((-1.0..1.0).contains(&x));
        }
    }

    #[test]
    fn kick_is_silent_before_its_onset() {
        for sound in [KickSound::SHARP, KickSound::SOFT] {
            let mut mix = Mix::new(48_000, 48_000);
            kick(&mut mix, &mut Rng::new(1), 0.5, 1.0, sound);
            let onset = mix.frame_at(0.5);
            assert!(mix.left[..onset].iter().all(|&s| s == 0.0));
            let first_ms: f32 = mix.left[onset..onset + 48].iter().map(|s| s.abs()).sum();
            assert!(first_ms > 0.0);
        }
    }

    #[test]
    fn midi_reference() {
        assert_eq!(midi_hz(69), 440.0);
        assert!((midi_hz(60) - 261.625_565).abs() < 1e-3);
    }
}

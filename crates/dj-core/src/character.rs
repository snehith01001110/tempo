//! A song's sound character (AN-06): about sixteen numbers from what the analysis already
//! measured, stored raw. The planner scales them across the library it chooses from
//! ([`CharacterScale`]) to find what "sounds like" a song and what contrasts with it (TX-10).
//! No learned model: OpenL3 is the candidate if this proves too coarse (`docs/m10/plan.md`
//! section 10).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a song sounds like, in raw units. A value the analysis could not measure is `None`
/// (a track without a beat grid has no tempo, swing or drum density).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SoundCharacter {
    /// Tempo folded into one octave, 80 to 160 BPM (a 170 BPM song reads 85).
    pub tempo_folded_bpm: Option<f32>,
    /// Share of the body's energy below 250 Hz (the engine EQ's low band), 0..1.
    pub low_share: Option<f32>,
    /// Share of the body's energy from 250 Hz to 4 kHz, 0..1.
    pub mid_share: Option<f32>,
    /// Share of the body's energy above 4 kHz, 0..1.
    pub high_share: Option<f32>,
    /// Share of the signal in the percussive part of the harmonic-percussive split, 0..1.
    pub percussive_share: Option<f32>,
    /// Attack density: the onset envelope's mean over the audible part (its own units, the
    /// same for every track).
    pub drum_density: Option<f32>,
    /// Dynamic range: the 95th less the 10th percentile of the beats' loudness, LU.
    pub dynamic_range_lu: Option<f32>,
    /// Body level before normalisation, LUFS.
    pub body_lufs: Option<f32>,
    /// Share of the song where a voice sings, 0..1; `None` until a source knows the vocals
    /// (AN-03: filled at a set's start, like the sections' vocal activity).
    pub vocal_share: Option<f32>,
    /// How fast the harmony changes: the mean distance (1 − cosine) between the notes of
    /// consecutive bars, 0..1.
    pub harmony_change: Option<f32>,
    /// Swing: where the strongest attack between two beats falls, as a share of the beat (0.5
    /// straight, about 0.67 for a triplet swing); the median over the song.
    pub swing: Option<f32>,
    /// Seconds from the first sound to the first drums (0 when the drums start at once).
    pub intro_s: Option<f32>,
    /// How tonal the song is (the key detector's tonalness), 0..1.
    pub tonalness: Option<f32>,
    /// The meter: beats in a bar (4, 3, …).
    pub beats_per_bar: Option<f32>,
    /// The analysis' overall energy, 0..1.
    pub energy: Option<f32>,
    /// How much the song moves: the standard deviation of its sections' energy, 0..1.
    pub energy_spread: Option<f32>,
}

/// The number of values in a [`SoundCharacter`].
pub const CHARACTER_LEN: usize = 16;

impl SoundCharacter {
    /// The values in a fixed order (the fields' order).
    pub fn values(&self) -> [Option<f32>; CHARACTER_LEN] {
        [
            self.tempo_folded_bpm,
            self.low_share,
            self.mid_share,
            self.high_share,
            self.percussive_share,
            self.drum_density,
            self.dynamic_range_lu,
            self.body_lufs,
            self.vocal_share,
            self.harmony_change,
            self.swing,
            self.intro_s,
            self.tonalness,
            self.beats_per_bar,
            self.energy,
            self.energy_spread,
        ]
    }
}

/// Folds `bpm` into one octave, 80 (inclusive) to 160 (exclusive).
pub fn fold_tempo(bpm: f64) -> Option<f32> {
    if !(bpm.is_finite() && bpm > 0.0) {
        return None;
    }
    let mut t = bpm;
    while t >= 160.0 {
        t /= 2.0;
    }
    while t < 80.0 {
        t *= 2.0;
    }
    Some(t as f32)
}

/// How each value of a library's characters spreads: its mean and standard deviation, so
/// characters can be compared in units of the library's own spread.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterScale {
    mean: [f32; CHARACTER_LEN],
    spread: [f32; CHARACTER_LEN],
}

impl CharacterScale {
    /// The scale of `characters` (a value no character has: mean 0, spread 1).
    pub fn of<'a>(characters: impl IntoIterator<Item = &'a SoundCharacter>) -> Self {
        let mut sum = [0.0f64; CHARACTER_LEN];
        let mut sq = [0.0f64; CHARACTER_LEN];
        let mut n = [0u32; CHARACTER_LEN];
        for c in characters {
            for (i, v) in c.values().iter().enumerate() {
                if let Some(v) = v {
                    sum[i] += f64::from(*v);
                    sq[i] += f64::from(*v) * f64::from(*v);
                    n[i] += 1;
                }
            }
        }
        let mut mean = [0.0f32; CHARACTER_LEN];
        let mut spread = [1.0f32; CHARACTER_LEN];
        for i in 0..CHARACTER_LEN {
            if n[i] > 0 {
                let m = sum[i] / f64::from(n[i]);
                let var = (sq[i] / f64::from(n[i]) - m * m).max(0.0);
                mean[i] = m as f32;
                // A value every song shares tells them apart by nothing; a tiny floor keeps
                // rounding noise from weighing as much as a real difference.
                spread[i] = (var.sqrt() as f32).max(1e-3);
            }
        }
        Self { mean, spread }
    }

    /// `c`'s values in units of the library's spread (`None` where unknown).
    pub fn scaled(&self, c: &SoundCharacter) -> [Option<f32>; CHARACTER_LEN] {
        let mut out = [None; CHARACTER_LEN];
        for (i, v) in c.values().iter().enumerate() {
            out[i] = v.map(|v| (v - self.mean[i]) / self.spread[i]);
        }
        out
    }

    /// How different two songs sound: the root mean square of their scaled differences over
    /// the values both know; `None` when they share none. Small is "sounds like", large is
    /// "contrast".
    pub fn distance(&self, a: &SoundCharacter, b: &SoundCharacter) -> Option<f32> {
        let (a, b) = (self.scaled(a), self.scaled(b));
        let mut sum = 0.0f32;
        let mut n = 0u32;
        for (x, y) in a.iter().zip(&b) {
            if let (Some(x), Some(y)) = (x, y) {
                sum += (x - y) * (x - y);
                n += 1;
            }
        }
        (n > 0).then(|| (sum / n as f32).sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_folds_into_one_octave() {
        assert_eq!(fold_tempo(170.0), Some(85.0));
        assert_eq!(fold_tempo(80.0), Some(80.0));
        assert_eq!(fold_tempo(160.0), Some(80.0));
        assert_eq!(fold_tempo(60.0), Some(120.0));
        assert_eq!(fold_tempo(0.0), None);
    }

    #[test]
    fn distance_is_in_the_library_spread_over_known_values() {
        let a = SoundCharacter {
            energy: Some(0.2),
            swing: Some(0.5),
            ..SoundCharacter::default()
        };
        let b = SoundCharacter {
            energy: Some(0.4),
            swing: None,
            ..SoundCharacter::default()
        };
        let c = SoundCharacter {
            energy: Some(0.6),
            swing: Some(0.6),
            ..SoundCharacter::default()
        };
        let scale = CharacterScale::of([&a, &b, &c]);
        assert_eq!(scale.distance(&a, &a), Some(0.0));
        let ab = scale.distance(&a, &b).unwrap();
        let ac = scale.distance(&a, &c).unwrap();
        assert!(ab < ac, "{ab} {ac}");
        assert_eq!(scale.distance(&a, &b), scale.distance(&b, &a), "symmetric");
        assert_eq!(
            scale.distance(&SoundCharacter::default(), &a),
            None,
            "nothing known in common"
        );
    }
}

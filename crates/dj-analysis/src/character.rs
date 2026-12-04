//! The sound character (AN-06) from what the analysis already measured: no new pass over the
//! audio, no model. See [`dj_core::character::SoundCharacter`] for what each value means.

use dj_core::analysis::TrackAnalysis;
use dj_core::character::{SoundCharacter, fold_tempo};

use crate::onset::{ONSET_FPS, OnsetEnvelope};

/// An onset-strength peak at least this many standard deviations high counts as an attack.
const ATTACK_MIN_STRENGTH: f32 = 1.5;

/// The character of `analysis`, with `onset` the envelope it was made from.
pub fn character(analysis: &TrackAnalysis, onset: &OnsetEnvelope) -> SoundCharacter {
    let audible = frame_range(
        analysis.bounds.start_s,
        analysis.bounds.end_s,
        onset.strength.len(),
    );
    let (low_share, mid_share, high_share) = band_shares(analysis);
    SoundCharacter {
        tempo_folded_bpm: analysis.grid.as_ref().and_then(|g| fold_tempo(g.tempo.bpm)),
        low_share,
        mid_share,
        high_share,
        percussive_share: Some((1.0 - analysis.key.harmonic_ratio).clamp(0.0, 1.0)),
        drum_density: attack_rate(onset, audible),
        dynamic_range_lu: dynamic_range(analysis),
        body_lufs: analysis.mix_map.as_ref().map(|m| m.body_lufs),
        vocal_share: vocal_share(analysis),
        harmony_change: harmony_change(analysis),
        swing: swing(analysis, onset),
        intro_s: analysis
            .mix_map
            .as_ref()
            .and_then(|m| m.drums_start_s)
            .map(|d| (d - analysis.bounds.start_s).max(0.0) as f32),
        tonalness: Some(analysis.key.tonalness),
        beats_per_bar: analysis.grid.as_ref().map(|g| f32::from(g.beats_per_bar)),
        energy: Some(analysis.energy),
        energy_spread: energy_spread(analysis),
    }
}

/// The vocal share from the sections' vocal activity (weighted by length), when known.
pub fn vocal_share(analysis: &TrackAnalysis) -> Option<f32> {
    let mut sum = 0.0;
    let mut len = 0.0;
    for s in &analysis.sections {
        let v = s.vocal_activity?;
        let d = (s.end_s - s.start_s).max(0.0);
        sum += f64::from(v) * d;
        len += d;
    }
    (len > 0.0).then(|| (sum / len) as f32)
}

fn frame_range(start_s: f64, end_s: f64, len: usize) -> std::ops::Range<usize> {
    let a = ((start_s * ONSET_FPS).max(0.0) as usize).min(len);
    let b = ((end_s * ONSET_FPS).max(0.0) as usize).min(len);
    a..b.max(a)
}

/// Share of energy per band (low, mid, high) over every beat.
fn band_shares(analysis: &TrackAnalysis) -> (Option<f32>, Option<f32>, Option<f32>) {
    let Some(map) = &analysis.mix_map else {
        return (None, None, None);
    };
    let mut power = [0.0f64; 3];
    for beat in &map.beat_band_lufs {
        for (p, l) in power.iter_mut().zip(beat) {
            *p += 10f64.powf(f64::from(*l) / 10.0);
        }
    }
    let total: f64 = power.iter().sum();
    if total <= 0.0 || !total.is_finite() {
        return (None, None, None);
    }
    let share = |i: usize| Some((power[i] / total) as f32);
    (share(0), share(1), share(2))
}

/// Attacks (onset-strength peaks) per second.
fn attack_rate(onset: &OnsetEnvelope, range: std::ops::Range<usize>) -> Option<f32> {
    let s = onset.strength.get(range)?;
    if s.len() < 3 {
        return None;
    }
    let peaks = s
        .windows(3)
        .filter(|w| w[1] >= ATTACK_MIN_STRENGTH && w[1] > w[0] && w[1] >= w[2])
        .count();
    Some((peaks as f64 / (s.len() as f64 / ONSET_FPS)) as f32)
}

/// The 95th less the 10th percentile of the beats' loudness.
fn dynamic_range(analysis: &TrackAnalysis) -> Option<f32> {
    let map = analysis.mix_map.as_ref()?;
    let mut l: Vec<f32> = map
        .beat_lufs
        .iter()
        .copied()
        .filter(|v| *v > -70.0)
        .collect();
    if l.len() < 4 {
        return None;
    }
    l.sort_by(f32::total_cmp);
    let at = |q: f64| l[((l.len() - 1) as f64 * q).round() as usize];
    Some(at(0.95) - at(0.10))
}

/// Mean distance (1 − cosine) between the summed notes of consecutive bars.
fn harmony_change(analysis: &TrackAnalysis) -> Option<f32> {
    let grid = analysis.grid.as_ref()?;
    let mut bars: Vec<(i32, [f32; 12])> = Vec::new();
    for (beat, notes) in grid.beats.iter().zip(&analysis.beat_notes) {
        if bars.last().is_none_or(|(b, _)| *b != beat.bar) {
            bars.push((beat.bar, [0.0; 12]));
        }
        if let Some((_, sum)) = bars.last_mut() {
            for (s, n) in sum.iter_mut().zip(notes) {
                *s += f32::from(*n);
            }
        }
    }
    let norm = |v: &[f32; 12]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let mut total = 0.0f32;
    let mut n = 0u32;
    for w in bars.windows(2) {
        let (a, b) = (&w[0].1, &w[1].1);
        let (na, nb) = (norm(a), norm(b));
        if na > 0.0 && nb > 0.0 {
            let cos = a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / (na * nb);
            total += 1.0 - cos.clamp(0.0, 1.0);
            n += 1;
        }
    }
    (n > 0).then(|| total / n as f32)
}

/// The median position (share of the beat) of the strongest attack strictly between two
/// beats, over beats where one stands out.
fn swing(analysis: &TrackAnalysis, onset: &OnsetEnvelope) -> Option<f32> {
    let grid = analysis.grid.as_ref()?;
    let mut at: Vec<f32> = Vec::new();
    for w in grid.beats.windows(2) {
        let (a, b) = (w[0].time_s, w[1].time_s);
        let len = b - a;
        if len <= 0.0 {
            continue;
        }
        // Between a fifth and four fifths of the beat: away from the beats' own attacks.
        let r = frame_range(a + 0.2 * len, a + 0.8 * len, onset.strength.len());
        let start = r.start;
        let Some((i, v)) = onset
            .strength
            .get(r)
            .and_then(|s| s.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1)))
        else {
            continue;
        };
        if *v >= ATTACK_MIN_STRENGTH {
            let t = (start + i) as f64 / ONSET_FPS;
            at.push(((t - a) / len) as f32);
        }
    }
    if at.len() < 8 {
        return None;
    }
    at.sort_by(f32::total_cmp);
    Some(at[at.len() / 2])
}

/// The standard deviation of the sections' energy, weighted by length.
fn energy_spread(analysis: &TrackAnalysis) -> Option<f32> {
    let total: f64 = analysis
        .sections
        .iter()
        .map(|s| (s.end_s - s.start_s).max(0.0))
        .sum();
    if total <= 0.0 {
        return None;
    }
    let mean: f64 = analysis
        .sections
        .iter()
        .map(|s| f64::from(s.energy) * (s.end_s - s.start_s).max(0.0))
        .sum::<f64>()
        / total;
    let var: f64 = analysis
        .sections
        .iter()
        .map(|s| (f64::from(s.energy) - mean).powi(2) * (s.end_s - s.start_s).max(0.0))
        .sum::<f64>()
        / total;
    Some(var.sqrt() as f32)
}

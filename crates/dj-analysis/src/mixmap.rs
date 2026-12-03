//! The mix map (M8, TR-08): a track's level beat by beat, how it opens and ends, and every
//! phrase boundary with what is sounding around it.
//!
//! Built from what analysis already measures: loudness, the low band, the grid's beats and
//! how strongly attacks support them, the harmonic share of the energy, and the sections.
//! Vocal lines join it when stems exist (TR-07).

use dj_core::analysis::{BeatGrid, Ending, IntroKind, Loudness, MixMap, MixPoint, Section};
use dj_core::config::MixMapConfig;

use crate::chroma::Harmony;
use crate::onset::{ONSET_FPS, OnsetEnvelope};

/// A grid beat counts as a strong attack from this support weight (as in grid refinement).
const STRONG_BEAT: f32 = 0.5;
/// The shortest beat period the attack pulse is looked for at, in seconds (240 BPM).
const PULSE_MIN_LAG_S: f64 = 0.25;
/// The longest beat period the attack pulse is looked for at, in seconds (50 BPM).
const PULSE_MAX_LAG_S: f64 = 1.2;
/// Seconds between samples of the smoothed level used to find a fade-out.
const LEVEL_STEP_S: f64 = 0.5;
/// The smoothed level averages this many seconds.
const LEVEL_WINDOW_S: f64 = 1.0;
/// A fade-out starts from body level: the 4 s before it are no more than this below it, LU.
const FADE_FROM_BODY_LU: f32 = 4.0;
/// The longest fade-out looked for, in seconds.
const FADE_MAX_S: f64 = 60.0;
/// A fade-out loses at least this share of its drop in its first half.
const FADE_FIRST_HALF_SHARE: f32 = 0.25;

fn power(db: f32) -> f64 {
    10f64.powf(f64::from(db) / 10.0)
}

fn db(p: f64) -> f32 {
    if p <= 1e-12 {
        -70.0
    } else {
        ((10.0 * p.log10()) as f32).max(-70.0)
    }
}

/// Power mean of levels in dB.
fn mean_db(values: impl Iterator<Item = f32>) -> Option<f32> {
    let (mut sum, mut n) = (0.0, 0usize);
    for v in values {
        sum += power(v);
        n += 1;
    }
    (n > 0).then(|| db(sum / n as f64))
}

/// The `q` quantile of levels above the floor.
fn quantile(values: &[f32], q: f64) -> f32 {
    let mut v: Vec<f32> = values.iter().copied().filter(|x| *x > -69.5).collect();
    if v.is_empty() {
        return -70.0;
    }
    v.sort_by(f32::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Momentary loudness of the 400 ms centred on `t`.
fn momentary_at(l: &Loudness, t: f64) -> Option<f32> {
    if l.momentary_lufs.is_empty() || l.momentary_hop_s <= 0.0 {
        return None;
    }
    // Value k covers the 400 ms ending at (k + 1) hops.
    let k = ((t + 0.2) / l.momentary_hop_s).round() as isize - 1;
    usize::try_from(k)
        .ok()
        .and_then(|k| l.momentary_lufs.get(k).copied())
}

/// Level averaged over `LEVEL_WINDOW_S` centred on `t`.
fn level_at(l: &Loudness, t: f64) -> f32 {
    let n = (LEVEL_WINDOW_S / l.momentary_hop_s.max(1e-3))
        .round()
        .max(1.0) as usize;
    mean_db((0..n).filter_map(|k| {
        momentary_at(
            l,
            t - LEVEL_WINDOW_S / 2.0 + (k as f64 + 0.5) * l.momentary_hop_s,
        )
    }))
    .unwrap_or(-70.0)
}

/// What the mix map is built from, besides the grid and the sections.
pub(crate) struct Inputs<'a> {
    /// The track's loudness series.
    pub(crate) loudness: &'a Loudness,
    /// Attack and band envelopes.
    pub(crate) onset: &'a OnsetEnvelope,
    /// Harmonic and percussive energy.
    pub(crate) harmony: &'a Harmony,
    /// Each beat's level in the EQ's three bands (`bands::per_beat`).
    pub(crate) beat_band_lufs: Vec<[f32; 3]>,
    /// The audible span, in seconds.
    pub(crate) bounds: (f64, f64),
    /// Bars per phrase, counted from a section's start.
    pub(crate) phrase_bars: u32,
}

/// Builds the mix map, and says for each downbeat's bar whether drums play over it (AN-02's
/// events read it).
pub(crate) fn build(
    grid: &BeatGrid,
    sections: &[Section],
    inputs: Inputs<'_>,
    cfg: &MixMapConfig,
) -> Option<(MixMap, Vec<(i32, bool)>)> {
    let Inputs {
        loudness,
        onset,
        harmony,
        beat_band_lufs,
        bounds,
        phrase_bars,
    } = inputs;
    if grid.beats.len() < 8 || loudness.momentary_lufs.is_empty() {
        return None;
    }
    let (start, end) = bounds;
    // Body level: 70th percentile of short-term loudness once the first window is full.
    let st_hop = loudness.short_term_hop_s.max(1e-3);
    let audible: Vec<f32> = loudness
        .short_term_lufs
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let t = (*i as f64 + 1.0) * st_hop;
            t >= start + 3.0 && t <= end
        })
        .map(|(_, v)| *v)
        .collect();
    // A song with long quiet stretches (a DJ tool's kick intro and outro, breakdowns) puts its
    // 70th percentile in them; integrated loudness gates quiet parts out, so the higher of the
    // two is the level when the song is going.
    let body_lufs = quantile(&audible, 0.7).max(loudness.integrated_lufs as f32);

    // Per-beat loudness and low band.
    let times: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
    let period = |i: usize| {
        if i + 1 < times.len() {
            times[i + 1] - times[i]
        } else if i > 0 {
            times[i] - times[i - 1]
        } else {
            0.5
        }
    };
    let hop = loudness.momentary_hop_s;
    let mut beat_lufs = Vec::with_capacity(times.len());
    let mut beat_low = Vec::with_capacity(times.len());
    for (i, &t) in times.iter().enumerate() {
        let b = t + period(i);
        let n = ((b - t) / hop).round().max(1.0) as usize;
        let level =
            mean_db((0..n).filter_map(|k| momentary_at(loudness, t + (k as f64 + 0.5) * hop)));
        beat_lufs.push(level.unwrap_or(-70.0));
        let fa = (t * ONSET_FPS).round().max(0.0) as usize;
        let fb = ((b * ONSET_FPS).round() as usize).min(onset.low_power.len());
        let low = if fb > fa {
            onset.low_power[fa..fb]
                .iter()
                .map(|p| f64::from(*p))
                .sum::<f64>()
                / (fb - fa) as f64
        } else {
            0.0
        };
        beat_low.push(db(low));
    }
    let body_low = quantile(&beat_low, 0.7);
    let beat_bass_db: Vec<f32> = beat_low.iter().map(|v| (v - body_low).max(-40.0)).collect();

    // Drums and pitched content over spans of beats. Drums play where the grid's beats land on
    // strong attacks, or, when the grid is wrong (a tempo or phase the attacks do not follow),
    // where the attacks pulse at a beat period over a sounding low band.
    let body_low_power = {
        let (fa, fb) = (
            (start * ONSET_FPS).max(0.0) as usize,
            ((end * ONSET_FPS) as usize).min(onset.low_power.len()),
        );
        let mut v: Vec<f32> = onset.low_power.get(fa..fb).unwrap_or_default().to_vec();
        v.sort_by(f32::total_cmp);
        v.get(((v.len().saturating_sub(1)) as f64 * 0.7).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    let drums = |from: usize, to: usize| {
        let to = to.min(grid.beats.len());
        let from = from.min(to);
        let n = to - from;
        n > 0 && {
            let strong = grid.beats[from..to]
                .iter()
                .filter(|b| b.weight >= STRONG_BEAT)
                .count();
            let t1 = times
                .get(to)
                .copied()
                .unwrap_or(times[to - 1] + period(to - 1));
            // Strong attacks on the beats count only over a sounding low band: rhythmic
            // syllables or hats over chords land on the beats too (AN-01).
            (strong as f32 >= cfg.drums_min_strong_share * n as f32
                && low_sounds(onset, times[from], t1, body_low_power, cfg))
                || pulses(onset, times[from], t1, body_low_power, cfg)
        }
    };
    let pitched = |t0: f64, t1: f64| {
        let (a, b) = (
            harmony.frame_at(t0),
            harmony.frame_at(t1).max(harmony.frame_at(t0) + 1),
        );
        let b = b.min(harmony.harmonic_energy.len());
        let h: f32 = harmony
            .harmonic_energy
            .get(a..b)
            .map_or(0.0, |x| x.iter().sum());
        let p: f32 = harmony
            .percussive_energy
            .get(a..b)
            .map_or(0.0, |x| x.iter().sum());
        h + p > 0.0 && h / (h + p) >= cfg.pitched_min_harmonic_share
    };
    let index_at = |t: f64| times.partition_point(|x| *x < t);

    // How it opens, and where the drums start.
    let intro = match sections.first() {
        Some(s) => {
            let (a, b) = (index_at(s.start_s), index_at(s.end_s));
            if !drums(a, b) {
                IntroKind::Beatless
            } else if pitched(s.start_s, s.end_s) {
                IntroKind::FullBand
            } else {
                IntroKind::DrumsOnly
            }
        }
        None => IntroKind::FullBand,
    };
    let bpb = usize::from(grid.beats_per_bar.max(1));
    let drums_start_s = grid
        .beats
        .iter()
        .enumerate()
        .filter(|(_, b)| b.beat_in_bar == 1 && b.bar >= 1)
        .find(|(i, _)| drums(*i, i + bpb))
        .map(|(_, b)| b.time_s);

    let bar_drums: Vec<(i32, bool)> = grid
        .beats
        .iter()
        .enumerate()
        .filter(|(_, b)| b.beat_in_bar == 1)
        .map(|(i, b)| (b.bar, drums(i, i + bpb)))
        .collect();

    let ending = ending(loudness, sections, body_lufs, bounds, cfg);
    let fade_start = match ending {
        Ending::FadeOut { start_s } => Some(start_s),
        _ => None,
    };

    // Every phrase boundary: each section start and every few bars inside a section.
    let level = |from: usize, to: usize| {
        let to = to.min(beat_lufs.len());
        let from = from.min(to);
        mean_db(beat_lufs[from..to].iter().copied()).map_or(-70.0, |v| v - body_lufs)
    };
    let low = |from: usize, to: usize| {
        let to = to.min(beat_bass_db.len());
        let from = from.min(to);
        mean_db(beat_bass_db[from..to].iter().copied()).unwrap_or(-40.0)
    };
    let downbeat_index = |bar: i32| {
        grid.beats
            .iter()
            .position(|b| b.bar == bar && b.beat_in_bar == 1)
    };
    let mut points = Vec::new();
    for (si, s) in sections.iter().enumerate() {
        let mut k = 0;
        while k < s.bars {
            let bar = s.start_bar + k as i32;
            if let Some(i) = downbeat_index(bar) {
                let t = times[i];
                let (before, after) = (2 * bpb, 4 * bpb);
                let after_end = times
                    .get(i + after)
                    .copied()
                    .unwrap_or(t + after as f64 * period(i));
                points.push(MixPoint {
                    bar,
                    time_s: t,
                    section: si as u32,
                    section_start: k == 0,
                    before_lu: level(i.saturating_sub(before), i),
                    after_lu: level(i, i + after),
                    drums_before: drums(i.saturating_sub(before), i),
                    drums_after: drums(i, i + after),
                    pitched_after: pitched(t, after_end),
                    low_after_db: low(i, i + after),
                    in_fade_out: fade_start.is_some_and(|f| t >= f - 2.0 * bpb as f64 * period(i)),
                    half_phrase: !k.is_multiple_of(phrase_bars.max(1)),
                    vocal: None,
                });
            }
            k += cfg.point_every_bars.max(1);
        }
    }

    Some((
        MixMap {
            body_lufs,
            beat_lufs,
            beat_bass_db,
            beat_band_lufs,
            intro,
            drums_start_s,
            ending,
            points,
        },
        bar_drums,
    ))
}

/// Whether the low band (below 150 Hz) from `t0` to `t1` (seconds) is within
/// `drums_max_low_below_body_db` of `body_low_power`.
fn low_sounds(
    onset: &OnsetEnvelope,
    t0: f64,
    t1: f64,
    body_low_power: f32,
    cfg: &MixMapConfig,
) -> bool {
    let n = onset.low_power.len();
    let fa = ((t0 * ONSET_FPS).max(0.0) as usize).min(n);
    let fb = ((t1 * ONSET_FPS).max(0.0) as usize).min(n);
    if fb <= fa || body_low_power <= 0.0 {
        return false;
    }
    let low = onset.low_power[fa..fb]
        .iter()
        .map(|p| f64::from(*p))
        .sum::<f64>()
        / (fb - fa) as f64;
    db(low) >= db(f64::from(body_low_power)) - cfg.drums_max_low_below_body_db
}

/// Whether drums play from `t0` to `t1` (seconds) by evidence that needs no beat grid: the
/// attack strength repeats at some beat period between `PULSE_MIN_LAG_S` and `PULSE_MAX_LAG_S`
/// (its normalized autocorrelation there stands at least `drums_min_pulse` above its lowest
/// value from half that period on), and the low band is within `drums_max_low_below_body_db`
/// of `body_low_power`.
fn pulses(
    onset: &OnsetEnvelope,
    t0: f64,
    t1: f64,
    body_low_power: f32,
    cfg: &MixMapConfig,
) -> bool {
    let n_all = onset.strength.len().min(onset.low_power.len());
    let fa = ((t0 * ONSET_FPS).max(0.0) as usize).min(n_all);
    let fb = ((t1 * ONSET_FPS).max(0.0) as usize).min(n_all).max(fa);
    let min_lag = (PULSE_MIN_LAG_S * ONSET_FPS).round() as usize;
    // At least two periods of the longest lag looked at must fit in the span.
    let max_lag = ((PULSE_MAX_LAG_S * ONSET_FPS).round() as usize).min((fb - fa) / 2);
    if max_lag < min_lag || body_low_power <= 0.0 {
        return false;
    }
    if !low_sounds(onset, t0, t1, body_low_power, cfg) {
        return false;
    }
    pulse_strength(onset, fa, fb, min_lag, max_lag) >= f64::from(cfg.drums_min_pulse)
}

/// How far the attack strength's autocorrelation over frames `fa..fb` stands above its valley
/// at half the lag, at the best lag in `min_lag..=max_lag` (frames).
fn pulse_strength(
    onset: &OnsetEnvelope,
    fa: usize,
    fb: usize,
    min_lag: usize,
    max_lag: usize,
) -> f64 {
    let s = &onset.strength[fa..fb];
    let mean = s.iter().map(|x| f64::from(*x)).sum::<f64>() / s.len() as f64;
    let d: Vec<f64> = s.iter().map(|x| f64::from(*x) - mean).collect();
    let c0: f64 = d.iter().map(|x| x * x).sum();
    if c0 <= 1e-12 {
        return 0.0;
    }
    // A repeat stands out: at its period the autocorrelation is well above where it was half a
    // period earlier. A slowly changing strength (a swell, a riser) correlates at every lag
    // and stands out at none.
    let first = min_lag / 2;
    let ac: Vec<f64> = (first..=max_lag)
        .map(|lag| {
            d[..d.len() - lag]
                .iter()
                .zip(&d[lag..])
                .map(|(x, y)| x * y)
                .sum::<f64>()
                / c0
        })
        .collect();
    let at = |lag: usize| ac[lag - first];
    (min_lag..=max_lag)
        .map(|lag| {
            let valley = (lag / 2..=lag).map(at).fold(f64::INFINITY, f64::min);
            at(lag) - valley
        })
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Least-squares line through `(x, y)`: slope and the share of variance it explains.
fn line(points: &[(f64, f32)]) -> Option<(f64, f64)> {
    let n = points.len() as f64;
    if n < 3.0 {
        return None;
    }
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| f64::from(p.1)).sum::<f64>() / n;
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for &(x, y) in points {
        let (dx, dy) = (x - mx, f64::from(y) - my);
        sxy += dx * dy;
        sxx += dx * dx;
        syy += dy * dy;
    }
    if sxx <= 0.0 || syy <= 0.0 {
        return None;
    }
    let slope = sxy / sxx;
    Some((slope, (sxy * sxy) / (sxx * syy)))
}

/// How the track ends. A recorded fade-out is a ramp: the level holds near body level, then
/// falls along a straight line (in dB) to the audible end, steeply, far enough and gradually
/// (music held to the end and then cut drops only at the very end). The knee is
/// where a flat-then-ramp fit of the last minute is best. A quiet last section without a ramp
/// is a quiet outro; otherwise the ending is cold.
fn ending(
    loudness: &Loudness,
    sections: &[Section],
    body: f32,
    bounds: (f64, f64),
    cfg: &MixMapConfig,
) -> Ending {
    let end = bounds.1 - LEVEL_WINDOW_S / 2.0;
    let samples: Vec<(f64, f32)> = {
        let mut v = Vec::new();
        let mut t = (end - FADE_MAX_S).max(bounds.0 + LEVEL_WINDOW_S);
        while t <= end {
            v.push((t, level_at(loudness, t)));
            t += LEVEL_STEP_S;
        }
        v
    };
    // The knee: flat before (8 s), ramp after, least squared error.
    let flat_n = (8.0 / LEVEL_STEP_S) as usize;
    let mut best: Option<(usize, f64)> = None;
    for k in flat_n..samples.len() {
        let ramp = &samples[k..];
        if ramp.last().map_or(0.0, |p| p.0) - samples[k].0 < cfg.fade_min_s {
            break;
        }
        let flat = &samples[k - flat_n..k];
        let mean = flat.iter().map(|p| f64::from(p.1)).sum::<f64>() / flat.len() as f64;
        let flat_sse: f64 = flat.iter().map(|p| (f64::from(p.1) - mean).powi(2)).sum();
        let Some((slope, _)) = line(ramp) else {
            continue;
        };
        let (mx, my) = (
            ramp.iter().map(|p| p.0).sum::<f64>() / ramp.len() as f64,
            ramp.iter().map(|p| f64::from(p.1)).sum::<f64>() / ramp.len() as f64,
        );
        let ramp_sse: f64 = ramp
            .iter()
            .map(|p| (f64::from(p.1) - (my + slope * (p.0 - mx))).powi(2))
            .sum();
        let sse = (flat_sse + ramp_sse) / (flat.len() + ramp.len()) as f64;
        if best.is_none_or(|(_, b)| sse < b) {
            best = Some((k, sse));
        }
    }
    let fade = best.and_then(|(k, _)| {
        let ramp = &samples[k..];
        let (slope, fit) = line(ramp)?;
        let t = samples[k].0;
        // Levels swing with every phrase: compare the level held before the knee with the level
        // of the last second, not single samples.
        let before = mean_db(samples[k.saturating_sub(flat_n)..k].iter().map(|p| p.1));
        let last = mean_db(ramp.iter().rev().take(2).map(|p| p.1)).unwrap_or(-70.0);
        let drop = before.map_or(0.0, |b| b - last);
        let from_body = before.is_some_and(|v| v >= body - FADE_FROM_BODY_LU);
        // Gradual: a fade loses level all the way; music held to the end and then cut (a final
        // hit and its reverb) loses almost none in the first half.
        let mid = t + (end - t) / 2.0;
        let at_mid = ramp
            .iter()
            .min_by(|a, b| (a.0 - mid).abs().total_cmp(&(b.0 - mid).abs()))
            .map_or(samples[k].1, |p| p.1);
        let gradual = before.unwrap_or(-70.0) - at_mid >= FADE_FIRST_HALF_SHARE * drop;
        (-slope >= f64::from(cfg.fade_min_slope_db_per_s)
            && fit >= f64::from(cfg.fade_min_fit)
            && drop >= cfg.fade_min_drop_db
            && from_body
            && gradual)
            .then_some(t)
    });
    if let Some(start_s) = fade {
        return Ending::FadeOut { start_s };
    }
    if let Some(last) = sections.last() {
        let hop = loudness.momentary_hop_s.max(1e-3);
        let quiet = mean_db(
            (0..((last.end_s - last.start_s) / hop) as usize)
                .filter_map(|k| momentary_at(loudness, last.start_s + (k as f64 + 0.5) * hop)),
        )
        .unwrap_or(-70.0);
        if sections.len() > 1 && quiet <= body - cfg.quiet_outro_lu {
            return Ending::QuietOutro {
                start_s: last.start_s,
            };
        }
    }
    Ending::Cold
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SR: u32 = 44_100;

    /// `seconds` of signal with `hit(t_since_onset)` added at every multiple of `every_s`.
    fn train(seconds: f64, every_s: f64, hit: impl Fn(f64) -> f64) -> Vec<f32> {
        let n = (seconds * f64::from(SR)) as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(SR);
                hit(t % every_s) as f32
            })
            .collect()
    }

    fn kick(t: f64) -> f64 {
        0.8 * (-t * 25.0).exp() * (std::f64::consts::TAU * 55.0 * t).sin()
    }

    fn body_low(onset: &OnsetEnvelope) -> f32 {
        let mut v = onset.low_power.clone();
        v.sort_by(f32::total_cmp);
        v[(v.len() - 1) * 7 / 10]
    }

    #[test]
    fn kicks_pulse_without_a_grid() {
        let cfg = MixMapConfig::default();
        let onset = OnsetEnvelope::new(&train(8.0, 0.5, kick), SR);
        let body = body_low(&onset);
        assert!(pulses(&onset, 0.0, 8.0, body, &cfg));
    }

    #[test]
    fn pads_risers_and_hats_alone_do_not() {
        let cfg = MixMapConfig::default();
        let full = OnsetEnvelope::new(&train(8.0, 0.5, kick), SR);

        // A pad: one held note, swelling slowly, against the low band of a full mix.
        let pad = train(8.0, 8.0, |t| {
            0.3 * (0.5 - 0.5 * (std::f64::consts::TAU * t / 8.0).cos())
                * (std::f64::consts::TAU * 220.0 * t).sin()
        });
        let onset = OnsetEnvelope::new(&pad, SR);
        assert!(!pulses(&onset, 0.0, 8.0, body_low(&full), &cfg));

        // A riser: noise swelling over eight seconds, low band included. Its attack strength
        // changes slowly and repeats at no period.
        let mut seed = 0x2545_f491_u32;
        let riser: Vec<f32> = (0..8 * SR as usize)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = f64::from(seed >> 8) / f64::from(1u32 << 24) * 2.0 - 1.0;
                (0.5 * noise * i as f64 / (8.0 * f64::from(SR))) as f32
            })
            .collect();
        let onset = OnsetEnvelope::new(&riser, SR);
        assert!(!pulses(&onset, 0.0, 8.0, body_low(&onset), &cfg));

        // Hats: high, short and regular, but nothing in the low band. Measured against the
        // low band of a full mix (kicks at body level).
        let hats = train(8.0, 0.25, |t| {
            0.3 * (-t * 200.0).exp() * (std::f64::consts::TAU * 9_000.0 * t).sin()
        });
        let onset = OnsetEnvelope::new(&hats, SR);
        assert!(!pulses(&onset, 0.0, 8.0, body_low(&full), &cfg));
    }

    #[test]
    fn a_span_too_short_for_two_periods_is_not_judged() {
        let cfg = MixMapConfig::default();
        let onset = OnsetEnvelope::new(&train(8.0, 0.5, kick), SR);
        assert!(!pulses(&onset, 1.0, 1.4, body_low(&onset), &cfg));
    }
}

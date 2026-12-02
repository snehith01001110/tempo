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

/// Builds the mix map. `bounds` is the audible span, in seconds.
pub(crate) fn build(
    grid: &BeatGrid,
    sections: &[Section],
    loudness: &Loudness,
    onset: &OnsetEnvelope,
    harmony: &Harmony,
    bounds: (f64, f64),
    cfg: &MixMapConfig,
) -> Option<MixMap> {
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

    // Drums and pitched content over spans of beats.
    let drums = |from: usize, to: usize| {
        let to = to.min(grid.beats.len());
        let from = from.min(to);
        let n = to - from;
        n > 0 && {
            let strong = grid.beats[from..to]
                .iter()
                .filter(|b| b.weight >= STRONG_BEAT)
                .count();
            strong as f32 >= cfg.drums_min_strong_share * n as f32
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
                });
            }
            k += cfg.point_every_bars.max(1);
        }
    }

    Some(MixMap {
        body_lufs,
        beat_lufs,
        beat_bass_db,
        intro,
        drums_start_s,
        ending,
        points,
    })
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

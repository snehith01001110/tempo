//! Section boundaries: bar-synchronous features, a self-similarity matrix, checkerboard
//! novelty, and boundary selection with a phrase-length prior (ADR 0008).

use dj_core::analysis::BeatGrid;
use dj_core::config::StructureConfig;

use crate::chroma::Harmony;
use crate::onset::{ONSET_FPS, OnsetEnvelope};
use crate::traits::Boundary;

/// One bar: its number and time span.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BarSpan {
    pub(crate) bar: i32,
    pub(crate) start: f64,
    pub(crate) end: f64,
}

/// Bars of the grid from bar 1 on (the pickup bar is not a section of its own).
pub(crate) fn bars(grid: &BeatGrid, end_s: f64) -> Vec<BarSpan> {
    let downbeats: Vec<(i32, f64)> = grid
        .downbeats()
        .filter(|b| b.bar >= 1)
        .map(|b| (b.bar, b.time_s))
        .collect();
    let mut out: Vec<BarSpan> = Vec::with_capacity(downbeats.len());
    for (i, &(bar, start)) in downbeats.iter().enumerate() {
        let end = downbeats.get(i + 1).map_or(end_s, |d| d.1);
        if end > start {
            out.push(BarSpan { bar, start, end });
        }
    }
    // A last bar cut short by the end of the audio (a fade or a final hit) is not a bar.
    if out.len() >= 2 {
        let typical = out[out.len() - 2].end - out[out.len() - 2].start;
        if let Some(last) = out.last()
            && last.end - last.start < 0.5 * typical
        {
            out.pop();
        }
    }
    out
}

/// Bar-synchronous feature vectors describing instrumentation and rhythm rather than pitch,
/// in physical log units so distances mean the same on every track: onset flux in four broad
/// bands (decades), the share of energy in each band (natural log), loudness and low-band
/// energy (decades), and onset density. Chord changes inside a section move energy within
/// these broad bands far less than a change of instrumentation does.
fn bar_features(bars: &[BarSpan], onset: &OnsetEnvelope, _harmony: &Harmony) -> Vec<Vec<f32>> {
    const GROUP: usize = 10;
    let groups = OnsetEnvelope::BANDS / GROUP;
    let frames = |b: &BarSpan| {
        let a = (b.start * ONSET_FPS).round().max(0.0) as usize;
        let e = ((b.end * ONSET_FPS).round() as usize).min(onset.mel.len());
        (a.min(e), e)
    };
    let mut feats: Vec<Vec<f32>> = bars
        .iter()
        .map(|b| {
            let (a, e) = frames(b);
            let n = (e - a).max(1) as f32;
            let mut energy = vec![0.0f32; groups];
            let mut flux = vec![0.0f32; groups];
            for t in a..e {
                for g in 0..groups {
                    let cur: f32 = onset.mel[t][g * GROUP..(g + 1) * GROUP].iter().sum();
                    energy[g] += cur / n;
                    if t > 0 {
                        let prev: f32 = onset.mel[t - 1][g * GROUP..(g + 1) * GROUP].iter().sum();
                        flux[g] += (cur - prev).max(0.0) / n;
                    }
                }
            }
            let power: f32 = onset.power[a..e].iter().sum::<f32>() / n;
            let low: f32 = onset.low_power[a..e].iter().sum::<f32>() / n;
            let density: f32 = onset.strength[a..e].iter().sum::<f32>() / n;
            let total: f32 = energy.iter().sum::<f32>().max(1e-6);
            let mut v: Vec<f32> = flux.iter().map(|f| (f + 0.01).log10()).collect();
            v.extend(energy.iter().map(|e| (e / total).max(1e-3).ln()));
            v.push((power + 1e-9).log10());
            v.push((low + 1e-9).log10());
            v.push(0.5 * density);
            v
        })
        .collect();
    // Each dimension is z-scored across bars.
    let dims = feats.first().map_or(0, Vec::len);
    for d in 0..dims {
        let n = feats.len() as f32;
        let mean = feats.iter().map(|f| f[d]).sum::<f32>() / n;
        let sd = (feats.iter().map(|f| (f[d] - mean).powi(2)).sum::<f32>() / n).sqrt();
        for f in &mut feats {
            f[d] = if sd > 1e-6 { (f[d] - mean) / sd } else { 0.0 };
        }
    }
    feats
}

/// Width of the similarity kernel in z-score units (per dimension).
const SIMILARITY_SIGMA: f32 = std::f32::consts::FRAC_1_SQRT_2;

thread_local! {
    static SIGMA_OVERRIDE: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// Similarity matrix: `exp(-d^2 / (2 sigma^2))` of bar feature vectors.
fn self_similarity(feats: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let sigma = SIGMA_OVERRIDE.with(|c| c.get()).unwrap_or(SIMILARITY_SIGMA);
    let dims = feats.first().map_or(1, Vec::len).max(1) as f32;
    let two_sigma2 = 2.0 * sigma * sigma * dims;
    feats
        .iter()
        .map(|a| {
            feats
                .iter()
                .map(|b| {
                    let d2: f32 = a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum();
                    (-d2 / two_sigma2).exp()
                })
                .collect()
        })
        .collect()
}

/// Checkerboard-kernel novelty (Foote 2000) at each bar with half-width `k` bars, normalized so
/// that windows truncated at the track edges stay comparable: the mean similarity within the
/// blocks before and after the bar (diagonal excluded) minus the mean similarity across them.
fn novelty(ssm: &[Vec<f32>], k: usize) -> Vec<f32> {
    let n = ssm.len();
    (0..n)
        .map(|b| {
            // Both blocks need at least two bars (a one-bar block has no internal similarity).
            if b < 2 || b + 2 > n {
                return 0.0;
            }
            let before = b.saturating_sub(k)..b;
            let after = b..(b + k).min(n);
            let mean =
                |rows: std::ops::Range<usize>, cols: std::ops::Range<usize>, skip_diag: bool| {
                    let (mut s, mut c) = (0.0f32, 0.0f32);
                    for i in rows {
                        for j in cols.clone() {
                            if skip_diag && i == j {
                                continue;
                            }
                            s += ssm[i][j];
                            c += 1.0;
                        }
                    }
                    (c > 0.0).then(|| s / c)
                };
            let cross = mean(before.clone(), after.clone(), false).unwrap_or(0.0);
            let within: Vec<f32> = [
                mean(before.clone(), before, true),
                mean(after.clone(), after, true),
            ]
            .into_iter()
            .flatten()
            .collect();
            // A one-bar block has no within-block pairs; treat it as self-consistent.
            let within = if within.is_empty() {
                1.0
            } else {
                within.iter().sum::<f32>() / within.len() as f32
            };
            (within - cross).max(0.0)
        })
        .collect()
}

/// Section boundaries on downbeats. The first boundary is the first bar.
pub(crate) fn boundaries(
    bars: &[BarSpan],
    onset: &OnsetEnvelope,
    harmony: &Harmony,
    cfg: &StructureConfig,
) -> Vec<Boundary> {
    let Some(first) = bars.first() else {
        return Vec::new();
    };
    let mut out = vec![Boundary {
        bar: first.bar,
        strength: 1.0,
    }];
    if bars.len() < 2 {
        return out;
    }
    let feats = bar_features(bars, onset, harmony);
    let ssm = self_similarity(&feats);
    // Two scales: half the configured kernel (short tags) and the full kernel.
    let k_full = cfg.novelty_kernel_bars.max(1) as usize;
    let k_half = (k_full / 2).max(1);
    let nov_a = novelty(&ssm, k_half);
    let nov_b = novelty(&ssm, k_full);
    // Relative to the track's strongest change, but never stretched past the floor.
    let raw: Vec<f32> = nov_a.iter().zip(&nov_b).map(|(a, b)| a.max(*b)).collect();
    let scale = raw
        .iter()
        .copied()
        .fold(0.0f32, f32::max)
        .max(cfg.novelty_floor.max(1e-6));
    let nov: Vec<f32> = raw.iter().map(|v| v / scale).collect();
    // The short kernel also reacts to repeating two-bar patterns (chord pairs) inside a
    // section. It only counts where its peak stands out against the bars four away; a
    // repeating pattern peaks there too, a genuine short section does not.
    let nov: Vec<f32> = (0..nov.len())
        .map(|i| {
            // Background: the short kernel at the same bar parity nearby (a repeating two-bar
            // pattern shows up there too).
            let mut same_parity: Vec<f32> = (1..=4usize)
                .flat_map(|m| [i.checked_sub(2 * m), Some(i + 2 * m)])
                .flatten()
                .filter(|&j| j < nov_a.len())
                .map(|j| nov_a[j])
                .collect();
            same_parity.sort_by(|a, b| a.total_cmp(b));
            let around = same_parity
                .get(same_parity.len() / 2)
                .copied()
                .unwrap_or(0.0);
            if nov_a[i] > 1.5 * around + 0.02 {
                nov[i]
            } else {
                nov_b[i] / scale
            }
        })
        .collect();

    // Dynamic programming over boundary positions: each boundary at bar index i, gap g bars
    // after the previous one, gains novelty(i) * prior(g) - threshold.
    let n = bars.len();
    let min_gap = cfg.min_section_bars.max(1) as usize;
    let prior = |gap: usize| -> f32 {
        if gap.is_multiple_of(8) {
            cfg.prior_multiple_of_8
        } else if gap.is_multiple_of(4) {
            cfg.prior_multiple_of_4
        } else {
            cfg.prior_other
        }
    };
    let mut best = vec![f32::MIN; n];
    let mut back = vec![usize::MAX; n];
    best[0] = 0.0;
    for i in 1..n {
        for p in 0..i {
            if best[p] == f32::MIN || i - p < min_gap {
                continue;
            }
            let gain = nov[i] * prior(i - p) - cfg.boundary_threshold;
            let score = best[p] + gain;
            if score > best[i] {
                best[i] = score;
                back[i] = p;
            }
        }
    }
    // The last section must also be at least `min_gap` bars: pick the best final boundary.
    let mut end = 0;
    for i in 0..n {
        if best[i] != f32::MIN && n - i >= min_gap && best[i] > best[end] {
            end = i;
        }
    }
    let mut chain = Vec::new();
    let mut cur = end;
    while cur != 0 && cur != usize::MAX {
        chain.push(cur);
        cur = back[cur];
    }
    chain.reverse();
    out.extend(chain.into_iter().map(|i| Boundary {
        bar: bars[i].bar,
        strength: nov[i].clamp(0.0, 1.0),
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    #[allow(clippy::print_stdout)]
    fn separation_probe() {
        let cfg = dj_core::config::AnalysisConfig::default();
        let specs: Vec<_> = dj_fixtures::catalog()
            .into_iter()
            .filter(|s| !s.expect_low_meter_confidence)
            .collect();
        let rendered: Vec<_> = specs.iter().map(dj_fixtures::render).collect();
        for sigma in [SIMILARITY_SIGMA] {
            SIGMA_OVERRIDE.with(|c| c.set(Some(sigma)));
            let (mut worst_true, mut worst_false) = (f32::MAX, 0.0f32);
            let (mut wt_name, mut wf_name) = (String::new(), String::new());
            for r in &rendered {
                let mono = r.mono();
                let onset = OnsetEnvelope::new(&mono, r.truth.sample_rate_hz);
                let harmony = Harmony::new(&mono, r.truth.sample_rate_hz, &cfg.key);
                let downbeats: Vec<(i32, f64)> = r
                    .truth
                    .beats
                    .iter()
                    .filter(|b| b.beat_in_bar == 1 && b.bar >= 1)
                    .map(|b| (b.bar, b.time_s))
                    .collect();
                let bars: Vec<BarSpan> = downbeats
                    .iter()
                    .enumerate()
                    .map(|(i, &(bar, start))| BarSpan {
                        bar,
                        start,
                        end: downbeats.get(i + 1).map_or(r.truth.music_end_s, |d| d.1),
                    })
                    .collect();
                let ssm = self_similarity(&bar_features(&bars, &onset, &harmony));
                let k2 = novelty(&ssm, 2);
                let k4 = novelty(&ssm, 4);
                let mx = k2.iter().chain(&k4).copied().fold(0.0f32, f32::max);
                println!(
                    "  max {:.3} {} ({} sections)",
                    mx,
                    r.truth.name,
                    r.truth.boundary_bars.len()
                );
                for (i, bar) in bars.iter().enumerate() {
                    let v = k2[i].max(k4[i]);
                    let is_true = r.truth.boundary_bars[1..].contains(&bar.bar);
                    let near_true = r
                        .truth
                        .boundary_bars
                        .iter()
                        .any(|&t| (t - bar.bar).abs() <= 1);
                    if is_true && v < worst_true {
                        worst_true = v;
                        wt_name = format!("{} bar {}", r.truth.name, bar.bar);
                    }
                    if !near_true && v > worst_false {
                        worst_false = v;
                        wf_name = format!("{} bar {}", r.truth.name, bar.bar);
                    }
                }
            }
            println!("(per-track max printed below for the default sigma)");
            println!(
                "sigma {sigma}: weakest true {worst_true:.3} ({wt_name}), strongest false {worst_false:.3} ({wf_name})"
            );
        }
    }

    #[test]
    #[ignore]
    #[allow(clippy::print_stdout)]
    fn novelty_probe() {
        let cfg = dj_core::config::AnalysisConfig::default();
        let mut diffs = 0;
        for spec in dj_fixtures::catalog() {
            if spec.expect_low_meter_confidence {
                continue;
            }
            let name = spec.name.as_str();
            let r = dj_fixtures::render(&spec);
            let mono = r.mono();
            let onset = OnsetEnvelope::new(&mono, r.truth.sample_rate_hz);
            let harmony = Harmony::new(&mono, r.truth.sample_rate_hz, &cfg.key);
            let downbeats: Vec<(i32, f64)> = r
                .truth
                .beats
                .iter()
                .filter(|b| b.beat_in_bar == 1 && b.bar >= 1)
                .map(|b| (b.bar, b.time_s))
                .collect();
            let bars: Vec<BarSpan> = downbeats
                .iter()
                .enumerate()
                .map(|(i, &(bar, start))| BarSpan {
                    bar,
                    start,
                    end: downbeats.get(i + 1).map_or(r.truth.music_end_s, |d| d.1),
                })
                .collect();
            let got: Vec<i32> = boundaries(&bars, &onset, &harmony, &cfg.structure)
                .iter()
                .map(|b| b.bar)
                .collect();
            if got != r.truth.boundary_bars {
                diffs += 1;
            }
            println!(
                "{name:24} truth {:?} got {:?} {}",
                r.truth.boundary_bars,
                got,
                if got == r.truth.boundary_bars {
                    "OK"
                } else {
                    "DIFF"
                }
            );
            if std::env::var("FEAT").is_ok_and(|v| v == name) {
                let f = bar_features(&bars, &onset, &harmony);
                for i in 28..38.min(f.len()) {
                    println!(
                        "  bar {}: {:?}",
                        bars[i].bar,
                        f[i].iter().map(|x| format!("{x:+.2}")).collect::<Vec<_>>()
                    );
                }
            }
            if std::env::var("NOV").is_ok_and(|v| v == name) {
                let ssm = self_similarity(&bar_features(&bars, &onset, &harmony));
                for k in [2usize, 4] {
                    println!(
                        "  k={k}: {:?}",
                        novelty(&ssm, k)
                            .iter()
                            .map(|x| format!("{x:.2}"))
                            .collect::<Vec<_>>()
                    );
                }
            }
        }
        println!("diffs: {diffs}");
    }
}

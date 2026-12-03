//! Per-section descriptors, roles, track energy and cue candidates.

use dj_core::analysis::{BeatGrid, Cue, CueKind, Section, SectionRole};
use dj_core::config::AnalysisConfig;

use crate::onset::{ONSET_FPS, OnsetEnvelope};
use crate::structure::BarSpan;
use crate::traits::Boundary;

/// Builds sections from boundaries over the bars.
pub(crate) fn sections(
    bars: &[BarSpan],
    boundaries: &[Boundary],
    grid: &BeatGrid,
    onset: &OnsetEnvelope,
    cfg: &AnalysisConfig,
) -> Vec<Section> {
    if bars.is_empty() || boundaries.is_empty() {
        return Vec::new();
    }
    let index_of = |bar: i32| bars.iter().position(|b| b.bar == bar);
    let mut spans: Vec<(usize, usize, f32)> = Vec::new();
    for (i, boundary) in boundaries.iter().enumerate() {
        let Some(lo) = index_of(boundary.bar) else {
            continue;
        };
        let hi = boundaries
            .get(i + 1)
            .and_then(|next| index_of(next.bar))
            .map_or(bars.len() - 1, |n| n.saturating_sub(1));
        if hi >= lo {
            spans.push((lo, hi, boundary.strength));
        }
    }
    let global = 60.0 / grid.tempo.bpm.max(1.0);
    let raw: Vec<RawSection> = spans
        .iter()
        .map(|&(lo, hi, strength)| {
            let (start, end) = (bars[lo].start, bars[hi].end);
            // Periodicity is measured at the section's own beat period: a track whose tempo
            // changes would otherwise look beatless where it departs from its global tempo.
            let period = local_period(grid, start, end).unwrap_or(global);
            measure(start, end, onset, period, strength)
        })
        .collect();
    // Energy relative to the track: min-max over sections of a loudness+density score.
    let scores: Vec<f32> = raw.iter().map(|r| r.energy_score).collect();
    let (min, max) = scores
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &s| (a.min(s), b.max(s)));
    let max_low = raw.iter().map(|r| r.low_db).fold(f32::MIN, f32::max);
    let n = spans.len();
    let mut out: Vec<Section> = spans
        .iter()
        .zip(&raw)
        .map(|(&(lo, hi, _), r)| {
            let energy = if max - min > 1e-6 {
                (r.energy_score - min) / (max - min)
            } else {
                0.5
            };
            Section {
                start_bar: bars[lo].bar,
                bars: (hi + 1 - lo) as u32,
                start_s: bars[lo].start,
                end_s: bars[hi].end,
                role: SectionRole::Low,
                energy,
                has_beat: r.periodicity >= cfg.descriptors.has_beat_min_periodicity,
                has_bass: r.low_db >= max_low + cfg.descriptors.has_bass_rel_db,
                vocal_activity: None,
                boundary_strength: r.boundary_strength,
                label: None,
            }
        })
        .collect();
    assign_roles(&mut out);
    debug_assert_eq!(out.len(), n);
    out
}

/// Median beat interval of the grid within `[start, end)`.
fn local_period(grid: &BeatGrid, start: f64, end: f64) -> Option<f64> {
    let times: Vec<f64> = grid
        .beats
        .iter()
        .map(|b| b.time_s)
        .filter(|&t| t >= start && t < end)
        .collect();
    let mut gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(f64::total_cmp);
    Some(gaps[gaps.len() / 2])
}

struct RawSection {
    energy_score: f32,
    low_db: f32,
    periodicity: f32,
    boundary_strength: f32,
}

fn measure(start: f64, end: f64, onset: &OnsetEnvelope, period: f64, strength: f32) -> RawSection {
    let a = (start * ONSET_FPS).round().max(0.0) as usize;
    let e = ((end * ONSET_FPS).round() as usize).min(onset.strength.len());
    let a = a.min(e);
    let n = (e - a).max(1) as f32;
    let power = onset.power[a..e].iter().sum::<f32>() / n;
    let low = onset.low_power[a..e].iter().sum::<f32>() / n;
    let density = onset.strength[a..e].iter().sum::<f32>() / n;
    // Periodicity: normalized autocorrelation of onset strength at the beat lag.
    let x = &onset.strength[a..e];
    let lag = (period * ONSET_FPS).round() as usize;
    let periodicity = if x.len() > 2 * lag && lag > 0 {
        let mean = x.iter().sum::<f32>() / x.len() as f32;
        let c: Vec<f32> = x.iter().map(|v| v - mean).collect();
        let e0: f32 = c.iter().map(|v| v * v).sum();
        // Allow a little tempo deviation: best of lag-1..=lag+1.
        let best = (lag.saturating_sub(1)..=lag + 1)
            .map(|l| {
                c[..c.len() - l]
                    .iter()
                    .zip(&c[l..])
                    .map(|(p, q)| p * q)
                    .sum::<f32>()
            })
            .fold(f32::MIN, f32::max);
        if e0 > 0.0 { (best / e0).max(0.0) } else { 0.0 }
    } else {
        0.0
    };
    RawSection {
        energy_score: 10.0 * (power + 1e-9).log10() + 3.0 * density,
        low_db: 10.0 * (low + 1e-12).log10(),
        periodicity,
        boundary_strength: strength,
    }
}

/// First section is an intro if it is quieter than the next; the last an outro if quieter than
/// the one before; everything else high or low around the median energy.
fn assign_roles(sections: &mut [Section]) {
    let n = sections.len();
    if n == 0 {
        return;
    }
    let mut energies: Vec<f32> = sections.iter().map(|s| s.energy).collect();
    energies.sort_by(|a, b| a.total_cmp(b));
    let median = energies[n / 2];
    for s in sections.iter_mut() {
        s.role = if s.energy >= median && s.energy > 0.0 {
            SectionRole::High
        } else {
            SectionRole::Low
        };
    }
    if n >= 2 {
        if sections[0].energy < sections[1].energy {
            sections[0].role = SectionRole::Intro;
        }
        if sections[n - 1].energy < sections[n - 2].energy {
            sections[n - 1].role = SectionRole::Outro;
        }
    }
}

/// Phrase starts: every section start, plus every `phrase_bars` bars inside a section.
fn phrase_starts(
    sections: &[Section],
    grid: &BeatGrid,
    phrase_bars: u32,
) -> Vec<(i32, f64, usize)> {
    let mut out = Vec::new();
    for (i, s) in sections.iter().enumerate() {
        let mut offset = 0;
        while offset < s.bars {
            let bar = s.start_bar + offset as i32;
            if let Some(t) = grid.bar_start_s(bar) {
                out.push((bar, t, i));
            }
            offset += phrase_bars.max(1);
        }
    }
    out
}

/// Mix-in and mix-out cue candidates.
pub(crate) fn cues(
    sections: &[Section],
    grid: &BeatGrid,
    bounds: (f64, f64),
    cfg: &AnalysisConfig,
) -> Vec<Cue> {
    let (start, end) = bounds;
    let length = (end - start).max(1e-6);
    let starts = phrase_starts(sections, grid, cfg.structure.phrase_bars);
    let mut mix_in: Vec<Cue> = Vec::new();
    let mut mix_out: Vec<Cue> = Vec::new();
    for &(bar, t, si) in &starts {
        let s = &sections[si];
        let position = ((t - start) / length) as f32;
        if position <= cfg.cues.mix_in_region_fraction {
            // Prefer early, beat-carrying, low-energy material (a DJ intro).
            let score = 0.4 * f32::from(u8::from(s.has_beat))
                + 0.3 * (1.0 - s.energy)
                + 0.2 * (1.0 - position / cfg.cues.mix_in_region_fraction.max(1e-6))
                + 0.1 * f32::from(u8::from(s.role == SectionRole::Intro));
            mix_in.push(Cue {
                kind: CueKind::MixIn,
                bar,
                time_s: t,
                section: si as u32,
                has_beat: s.has_beat,
                has_bass: s.has_bass,
                energy: s.energy,
                score,
            });
        }
        if position >= 1.0 - cfg.cues.mix_out_region_fraction {
            // Prefer late, beat-carrying, low-energy material (a DJ outro).
            let lateness = (position - (1.0 - cfg.cues.mix_out_region_fraction))
                / cfg.cues.mix_out_region_fraction.max(1e-6);
            let score = 0.4 * f32::from(u8::from(s.has_beat))
                + 0.3 * (1.0 - s.energy)
                + 0.2 * lateness.clamp(0.0, 1.0)
                + 0.1 * f32::from(u8::from(s.role == SectionRole::Outro));
            mix_out.push(Cue {
                kind: CueKind::MixOut,
                bar,
                time_s: t,
                section: si as u32,
                has_beat: s.has_beat,
                has_bass: s.has_bass,
                energy: s.energy,
                score,
            });
        }
    }
    let keep = cfg.cues.max_candidates_each as usize;
    for list in [&mut mix_in, &mut mix_out] {
        list.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.bar.cmp(&b.bar)));
        list.truncate(keep);
    }
    mix_in.extend(mix_out);
    mix_in
}

/// Overall track energy, 0..1, comparable across tracks: tempo, how much of the track carries
/// a beat, and how dense its attacks are. Provisional until the planner (M3) calibrates it.
pub(crate) fn track_energy(grid: Option<&BeatGrid>, sections: &[Section]) -> f32 {
    let Some(grid) = grid else {
        return 0.1;
    };
    let tempo = ((grid.tempo.bpm - 70.0) / 110.0).clamp(0.0, 1.0) as f32;
    let total_bars: u32 = sections.iter().map(|s| s.bars).sum::<u32>().max(1);
    let beat_share = sections
        .iter()
        .filter(|s| s.has_beat)
        .map(|s| s.bars)
        .sum::<u32>() as f32
        / total_bars as f32;
    let supported = grid.beats.iter().filter(|b| b.weight > 0.5).count() as f32
        / grid.beats.len().max(1) as f32;
    (0.4 * tempo + 0.3 * beat_share + 0.3 * supported).clamp(0.0, 1.0)
}

/// Vocal activity per section from separated stems: the vocal stem's share of the energy of
/// all stems over the section, mapped linearly from `vocal_share_silent` (0) to
/// `vocal_share_full` (1). Sections stay `None` when there is no vocal stem.
pub fn add_vocal_activity(
    sections: &mut [Section],
    stems: &dj_core::stems::StemAudio,
    cfg: &dj_core::config::DescriptorConfig,
) {
    use dj_core::stems::Stem;
    let Some(vocals) = stems.get(Stem::Vocals) else {
        return;
    };
    let sr = f64::from(stems.sample_rate_hz);
    let energy = |channels: &[Vec<f32>], a: usize, b: usize| -> f64 {
        channels
            .iter()
            .map(|ch| {
                ch.get(a..b.min(ch.len()))
                    .unwrap_or_default()
                    .iter()
                    .map(|&v| f64::from(v) * f64::from(v))
                    .sum::<f64>()
            })
            .sum()
    };
    for s in sections.iter_mut() {
        let (a, b) = ((s.start_s * sr) as usize, (s.end_s * sr) as usize);
        let total: f64 = stems.stems.iter().map(|(_, c)| energy(c, a, b)).sum();
        let share = if total > 0.0 {
            (energy(vocals, a, b) / total) as f32
        } else {
            0.0
        };
        let x = (share - cfg.vocal_share_silent) / (cfg.vocal_share_full - cfg.vocal_share_silent);
        s.vocal_activity = Some(x.clamp(0.0, 1.0));
    }
}

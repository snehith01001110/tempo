//! Beat-grid refinement (ADR 0007).
//!
//! Raw beats from a tracker are coarse and incomplete. This stage:
//!
//! 1. assigns every raw beat an integer beat index (tolerating missed and spurious beats);
//! 2. checks the tempo octave (half/double) and records the alternate tempo;
//! 3. predicts every beat across the audible region and snaps each to the start of a nearby
//!    attack, weighted by salience (no attack: weight zero, the beat is kept);
//! 4. fits straight lines where the tempo is constant and a local quadratic where it moves;
//! 5. decides the downbeat phase once per track by a confidence-weighted vote;
//! 6. numbers bars and scores grid stability and meter confidence.

use dj_core::analysis::{Beat, BeatGrid, GridSegment, Tempo};
use dj_core::config::AnalysisConfig;

use crate::onset::{AttackEnvelopes, ONSET_FPS, OnsetEnvelope};
use crate::tempo;
use crate::traits::RawBeats;

/// Everything grid refinement needs.
pub(crate) struct GridInput<'a> {
    pub(crate) raw: &'a RawBeats,
    pub(crate) attacks: &'a AttackEnvelopes,
    pub(crate) onset: &'a OnsetEnvelope,
    /// Audible region `(start, end)` in seconds.
    pub(crate) bounds: (f64, f64),
    /// Where the signal itself ends (at or after `bounds.1`): the grid runs on through a fade
    /// that falls below the silence threshold.
    pub(crate) signal_end: f64,
    pub(crate) cfg: &'a AnalysisConfig,
    /// Whether the raw tempo came from a model (its octave choice is trusted more).
    pub(crate) model_tempo: bool,
}

/// A beat during refinement.
#[derive(Clone, Copy, Debug)]
struct Slot {
    /// Beat index.
    k: i64,
    /// Current time estimate.
    t: f64,
    /// Snapped attack time, if any.
    onset: Option<f64>,
    /// Fit weight (0 = no supporting attack).
    w: f64,
    /// Downbeat evidence from the tracker.
    downbeat: f32,
}

/// Minimum number of raw beats for a grid.
const MIN_RAW_BEATS: usize = 8;
/// An alternative tempo octave replaces a model's choice only if this much stronger: the guard
/// catches gross octave errors, it does not second-guess the model.
const MODEL_OCTAVE_SWITCH: f64 = 3.0;
/// A line may not leave this many consecutive strongly supported beats as outliers.
const MAX_OUTLIER_RUN: usize = 4;
/// Weight from which a beat's attack counts as strong support.
const STRONG_SUPPORT: f64 = 0.5;
/// A line needs at least this many strongly supported beats: one fitted through a handful
/// (a hats-only intro next to the first bars of drums) has a slope that is mostly noise, and
/// extrapolating it drifts by tens of milliseconds. Such stretches borrow a neighbour's line.
const MIN_LINE_SUPPORT: usize = 8;
/// Half-width of the local quadratic fit used where tempo varies, in beats.
const LOCAL_HALF_WIDTH: i64 = 8;

/// The refined grid and the downbeat evidence it was voted on.
pub(crate) struct Refined {
    pub(crate) grid: BeatGrid,
    /// Snapped attack times per grid beat (diagnostics and reports).
    pub(crate) onsets: Vec<Option<f64>>,
}

/// Builds the grid. `dsp_evidence` supplies downbeat evidence for beat times when the tracker
/// gave none. Returns `None` when there is no beat to follow.
pub(crate) fn refine(
    input: &GridInput<'_>,
    dsp_evidence: &dyn Fn(&[f64]) -> Vec<f32>,
) -> Option<Refined> {
    let cfg = input.cfg;
    let (raw_t, raw_d) = clean_raw(input.raw);
    if raw_t.len() < MIN_RAW_BEATS {
        return None;
    }
    let period0 = median_period(&raw_t)?;

    // 1. Integer indices.
    let mut slots = assign_indices(&raw_t, &raw_d, period0);
    if slots.len() < MIN_RAW_BEATS {
        return None;
    }

    // 2. Tempo octave.
    let base_bpm = 60.0 / period_from_slots(&slots).unwrap_or(period0);
    let (factor, alt_factor) = choose_octave(input, base_bpm);
    match factor {
        Octave::Double => {
            for s in &mut slots {
                s.k *= 2;
            }
        }
        Octave::Half => {
            let parity = best_parity(&slots, input.attacks, cfg);
            slots.retain(|s| s.k.rem_euclid(2) == parity);
            for s in &mut slots {
                s.k = (s.k - parity) / 2;
            }
        }
        Octave::Same => {}
    }

    // 3. Predict every beat over the audible region, correct half-beat phase slips, then snap.
    let mut grid = predict_all(&slots, input.bounds)?;
    // A model's beat phase is trusted; the DSP tracker can lock onto off-beats.
    let corrected = if input.model_tempo {
        None
    } else {
        correct_phase(&grid, input.attacks, cfg)
    };
    if let Some(corrected) = corrected {
        let (times, evidence): (Vec<f64>, Vec<f32>) =
            corrected.iter().map(|s| (s.t, s.downbeat)).unzip();
        let period = period_from_slots(&grid).unwrap_or(period0);
        let reslots = assign_indices(&times, &evidence, period);
        if reslots.len() >= MIN_RAW_BEATS {
            grid = predict_all(&reslots, input.bounds)?;
        }
    }
    for pass in 0..2 {
        let window = if pass == 0 {
            f64::from(cfg.grid.snap_window_ms) / 1e3
        } else {
            (f64::from(cfg.grid.outlier_ms) / 1e3).max(0.008)
        };
        snap(&mut grid, input.attacks, window, cfg);
        fit(&mut grid, cfg, input.model_tempo);
    }
    extend_tail(&mut grid, input.signal_end);

    // Raw downbeat evidence onto grid beats (nearest raw beat within 60 ms).
    let have_model_evidence = !input.raw.downbeat_evidence.is_empty();
    if have_model_evidence {
        for s in &mut grid {
            s.downbeat = nearest_evidence(&raw_t, &raw_d, s.t, 0.06);
        }
    } else {
        let times: Vec<f64> = grid.iter().map(|s| s.t).collect();
        for (s, d) in grid.iter_mut().zip(dsp_evidence(&times)) {
            s.downbeat = d;
        }
    }

    // 5. Downbeat vote.
    let bpb = i64::from(cfg.meter.beats_per_bar);
    let vote4 = vote(&grid, bpb, cfg);
    let vote3 = vote(&grid, 3, cfg);
    let mut meter_confidence = calibrate_margin(vote4.margin, cfg.meter.min_vote_margin);
    if vote3.margin > vote4.margin + 0.1 && bpb != 3 {
        // Downbeats recur every three beats more consistently than every four: not 4/4.
        meter_confidence = meter_confidence.min(0.25);
    }

    // 6. Bars.
    let period = period_from_slots(&grid).unwrap_or(period0);
    let first_downbeat = grid
        .iter()
        .find(|s| (s.k - vote4.phase).rem_euclid(bpb) == 0 && s.t >= input.bounds.0 - 0.25 * period)
        .map(|s| s.k)?;
    let beats: Vec<Beat> = grid
        .iter()
        .map(|s| {
            let rel = s.k - first_downbeat;
            let bar = rel.div_euclid(bpb) + 1;
            Beat {
                time_s: s.t,
                bar: bar as i32,
                beat_in_bar: (rel.rem_euclid(bpb) + 1) as u8,
                weight: s.w as f32,
            }
        })
        .collect();

    let segments = segments_of(&grid, cfg);
    let bpm = global_bpm(&grid, &segments);
    let alt_bpm = alt_factor.map(|f| bpm * f);
    let stability = grid_stability(&grid, cfg);
    let onsets = grid.iter().map(|s| s.onset).collect();
    Some(Refined {
        grid: BeatGrid {
            beats,
            segments,
            tempo: Tempo { bpm, alt_bpm },
            beats_per_bar: cfg.meter.beats_per_bar,
            grid_stability: stability,
            meter_confidence,
        },
        onsets,
    })
}

/// Sorted raw beats with near-duplicates (under 30 ms apart) merged.
fn clean_raw(raw: &RawBeats) -> (Vec<f64>, Vec<f32>) {
    let mut pairs: Vec<(f64, f32)> = raw
        .beats_s
        .iter()
        .enumerate()
        .filter(|(_, t)| t.is_finite())
        .map(|(i, &t)| (t, raw.downbeat_evidence.get(i).copied().unwrap_or(0.0)))
        .collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f32)> = Vec::with_capacity(pairs.len());
    for (t, d) in pairs {
        if let Some(last) = out.last_mut()
            && t - last.0 < 0.03
        {
            last.1 = last.1.max(d);
            continue;
        }
        out.push((t, d));
    }
    out.into_iter().unzip()
}

fn median_period(times: &[f64]) -> Option<f64> {
    let mut ibis: Vec<f64> = times
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| (0.2..=2.0).contains(&d))
        .collect();
    if ibis.is_empty() {
        return None;
    }
    ibis.sort_by(|a, b| a.total_cmp(b));
    Some(ibis[ibis.len() / 2])
}

/// Assigns integer indices by rounding gaps to multiples of the local period. Beats closer than
/// half a period to the previous one are dropped as spurious.
fn assign_indices(times: &[f64], evidence: &[f32], period0: f64) -> Vec<Slot> {
    let mut slots = Vec::with_capacity(times.len());
    let mut recent: Vec<f64> = Vec::new();
    let mut prev: Option<(i64, f64)> = None;
    for (i, &t) in times.iter().enumerate() {
        let d = evidence.get(i).copied().unwrap_or(0.0);
        let Some((pk, pt)) = prev else {
            slots.push(Slot {
                k: 0,
                t,
                onset: None,
                w: 1.0,
                downbeat: d,
            });
            prev = Some((0, t));
            continue;
        };
        let local = if recent.len() >= 4 {
            let mut r = recent.clone();
            r.sort_by(|a, b| a.total_cmp(b));
            r[r.len() / 2]
        } else {
            period0
        };
        let gap = t - pt;
        let steps = (gap / local).round() as i64;
        if steps < 1 {
            continue;
        }
        let k = pk + steps;
        recent.push(gap / steps as f64);
        if recent.len() > 8 {
            recent.remove(0);
        }
        slots.push(Slot {
            k,
            t,
            onset: None,
            w: 1.0,
            downbeat: d,
        });
        prev = Some((k, t));
    }
    slots
}

/// Median seconds per beat index step.
fn period_from_slots(slots: &[Slot]) -> Option<f64> {
    let mut steps: Vec<f64> = slots
        .windows(2)
        .filter(|w| w[1].k > w[0].k)
        .map(|w| (w[1].t - w[0].t) / (w[1].k - w[0].k) as f64)
        .collect();
    if steps.is_empty() {
        return None;
    }
    steps.sort_by(|a, b| a.total_cmp(b));
    Some(steps[steps.len() / 2])
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Octave {
    Same,
    Double,
    Half,
}

/// Chooses the tempo octave and returns the factor of the alternate tempo relative to the
/// chosen one (2.0 or 0.5), if its evidence is close enough to record.
fn choose_octave(input: &GridInput<'_>, bpm: f64) -> (Octave, Option<f64>) {
    let cfg = &input.cfg.tempo;
    let max_lag = (4.0 * 60.0 / cfg.min_bpm * ONSET_FPS).ceil() as usize + 2;
    let acf = tempo::autocorrelation(&input.onset.beat_strength, max_lag);
    let in_range = |b: f64| (cfg.min_bpm..=cfg.max_bpm).contains(&b);
    let score = |b: f64| {
        if in_range(b) {
            tempo::strength(&acf, b, cfg)
        } else {
            0.0
        }
    };
    let candidates = [
        (Octave::Same, bpm, score(bpm)),
        (Octave::Double, 2.0 * bpm, score(2.0 * bpm)),
        (Octave::Half, 0.5 * bpm, score(0.5 * bpm)),
    ];
    let switch = if input.model_tempo {
        MODEL_OCTAVE_SWITCH
    } else {
        1.0
    };
    let mut chosen = candidates[0];
    for c in &candidates[1..] {
        if c.2 > chosen.2 * switch && c.2 > 0.0 {
            chosen = *c;
        }
    }
    let alt = candidates
        .iter()
        .filter(|c| c.0 != chosen.0 && c.2 > 0.0)
        .filter(|c| (c.1 / chosen.1 - 2.0).abs() < 1e-9 || (c.1 / chosen.1 - 0.5).abs() < 1e-9)
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .filter(|c| chosen.2 <= 0.0 || c.2 / chosen.2 >= cfg.alternate_tempo_min_ratio)
        .map(|c| c.1 / chosen.1);
    (chosen.0, alt)
}

/// When halving the tempo, which parity of beat indices carries the stronger attacks.
fn best_parity(slots: &[Slot], attacks: &AttackEnvelopes, cfg: &AnalysisConfig) -> i64 {
    let window = f64::from(cfg.grid.snap_window_ms) / 1e3;
    let mut sum = [0.0f64; 2];
    for s in slots {
        let salience = attacks
            .attack_near(s.t, window)
            .map_or(0.0, |a| f64::from(a.jump_db));
        sum[s.k.rem_euclid(2) as usize] += salience + 10.0 * f64::from(s.downbeat);
    }
    if sum[1] > sum[0] { 1 } else { 0 }
}

/// Predicts every beat index from the first to the last raw beat, extended to the audible
/// bounds with the local period at each end.
fn predict_all(slots: &[Slot], bounds: (f64, f64)) -> Option<Vec<Slot>> {
    let first = slots.first()?;
    let last = slots.last()?;
    let mut out = Vec::new();
    // Interior: linear interpolation between neighbouring observations.
    for pair in slots.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        for k in a.k..b.k {
            let x = (k - a.k) as f64 / (b.k - a.k) as f64;
            out.push(Slot {
                k,
                t: a.t + (b.t - a.t) * x,
                onset: None,
                w: 0.0,
                downbeat: if k == a.k { a.downbeat } else { 0.0 },
            });
        }
    }
    out.push(Slot { w: 0.0, ..*last });
    let edge_period = |s: &[Slot]| period_from_slots(s);
    let head_period = edge_period(&slots[..slots.len().min(17)])?;
    let tail_period = edge_period(&slots[slots.len().saturating_sub(17)..])?;
    // Extend backwards to the audible start (half a beat of tolerance).
    let mut head = Vec::new();
    let mut k = first.k - 1;
    loop {
        let t = first.t - (first.k - k) as f64 * head_period;
        if t < bounds.0 - 0.5 * head_period {
            break;
        }
        head.push(Slot {
            k,
            t,
            onset: None,
            w: 0.0,
            downbeat: 0.0,
        });
        k -= 1;
    }
    head.reverse();
    let mut k = last.k + 1;
    loop {
        let t = last.t + (k - last.k) as f64 * tail_period;
        if t > bounds.1 {
            break;
        }
        out.push(Slot {
            k,
            t,
            onset: None,
            w: 0.0,
            downbeat: 0.0,
        });
        k += 1;
    }
    head.extend(out);
    // Drop interior beats that fall before the audible start (raw beats in leading silence).
    head.retain(|s| s.t >= bounds.0 - 0.5 * head_period && s.t <= bounds.1 + 0.5 * tail_period);
    Some(head)
}

/// Continues the fitted grid past the audible end to `signal_end` at its last period: a
/// fade-out carries on below the silence threshold, and so does its beat.
fn extend_tail(grid: &mut Vec<Slot>, signal_end: f64) {
    let n = grid.len();
    if n < 2 {
        return;
    }
    let (a, b) = (grid[n - 2], grid[n - 1]);
    let period = (b.t - a.t) / (b.k - a.k).max(1) as f64;
    if period <= 0.0 {
        return;
    }
    let mut k = b.k + 1;
    loop {
        let t = b.t + (k - b.k) as f64 * period;
        if t > signal_end {
            break;
        }
        grid.push(Slot {
            k,
            t,
            onset: None,
            w: 0.0,
            downbeat: 0.0,
        });
        k += 1;
    }
}

/// Cost of switching between "in phase" and "slipped by half a beat", in units of per-beat
/// log evidence: a slip must be supported by several beats before it is believed.
const PHASE_SWITCH_COST: f64 = 6.0;
/// Shortest stretch accepted as slipped, in beats.
const PHASE_MIN_RUN: usize = 8;

/// Finds stretches of the predicted grid that slipped by half a beat onto the off-beats. Beats
/// should sit on the kicks and snares (the loudest attacks below 4 kHz), not on off-beat bass
/// and hats. A two-state Viterbi pass over per-beat evidence (log ratio of off-beat to on-beat
/// backbone level) with a switching cost finds the slipped stretches, which are moved by half
/// a beat. Returns `None` if nothing changed.
fn correct_phase(
    grid: &[Slot],
    attacks: &AttackEnvelopes,
    cfg: &AnalysisConfig,
) -> Option<Vec<Slot>> {
    if grid.len() < PHASE_MIN_RUN {
        return None;
    }
    let window = 0.5 * f64::from(cfg.grid.snap_window_ms) / 1e3;
    // Kicks and snares are the loudest attacks below 4 kHz; off-beat bass and hats are
    // quieter. Jumps saturate (any onset after a quiet moment jumps far), so compare levels.
    let backbone = |t: f64| -> f64 {
        [0usize, 1]
            .iter()
            .filter_map(|&band| attacks.attack_in_band(band, t, window))
            .map(|a| f64::from(10f32.powf(a.peak_db / 20.0)))
            .fold(0.0f64, f64::max)
    };
    let half_period = |i: usize| -> f64 {
        let j = if i + 1 < grid.len() {
            i + 1
        } else {
            i.saturating_sub(1)
        };
        0.5 * (grid[j].t - grid[i].t).abs() / (grid[j].k - grid[i].k).abs().max(1) as f64
    };
    let evidence: Vec<f64> = (0..grid.len())
        .map(|i| {
            let on = backbone(grid[i].t);
            let off = backbone(grid[i].t + half_period(i));
            let eps = 1e-4;
            ((off + eps) / (on + eps)).ln().clamp(-3.0, 3.0)
        })
        .collect();
    // Viterbi: state 0 = in phase (score -e), state 1 = slipped (score +e).
    let n = grid.len();
    let mut score = [[0.0f64; 2]; 2];
    let mut back = vec![[0u8; 2]; n];
    score[0] = [-evidence[0], evidence[0] - PHASE_SWITCH_COST];
    for i in 1..n {
        let prev = score[0];
        let mut next = [0.0f64; 2];
        for (state, gain) in [(0usize, -evidence[i]), (1, evidence[i])] {
            let stay = prev[state];
            let switch = prev[1 - state] - PHASE_SWITCH_COST;
            if stay >= switch {
                next[state] = stay + gain;
                back[i][state] = state as u8;
            } else {
                next[state] = switch + gain;
                back[i][state] = (1 - state) as u8;
            }
        }
        score[0] = next;
    }
    let mut state = if score[0][1] > score[0][0] { 1u8 } else { 0u8 };
    let mut states = vec![0u8; n];
    for i in (0..n).rev() {
        states[i] = state;
        state = back[i][usize::from(state)];
    }
    // Apply only runs long enough to be believed.
    let mut out = grid.to_vec();
    let mut changed = false;
    let mut i = 0;
    while i < n {
        if states[i] == 1 {
            let start = i;
            while i < n && states[i] == 1 {
                i += 1;
            }
            if i - start >= PHASE_MIN_RUN {
                for (j, slot) in out.iter_mut().enumerate().take(i).skip(start) {
                    slot.t += half_period(j);
                }
                changed = true;
            }
        } else {
            i += 1;
        }
    }
    changed.then_some(out)
}

/// Snaps each beat to the start of the most salient attack within `window` seconds.
fn snap(grid: &mut [Slot], attacks: &AttackEnvelopes, window: f64, cfg: &AnalysisConfig) {
    let found: Vec<Option<(f64, f32)>> = grid
        .iter()
        .map(|s| {
            attacks
                .attack_near(s.t, window)
                .map(|a| (a.start_s, a.jump_db))
        })
        .collect();
    let mut saliences: Vec<f32> = found.iter().flatten().map(|&(_, j)| j).collect();
    saliences.sort_by(|a, b| a.total_cmp(b));
    let reference = if saliences.is_empty() {
        1.0
    } else {
        saliences[(saliences.len() * 3 / 4).min(saliences.len() - 1)].max(1e-3)
    };
    for (s, f) in grid.iter_mut().zip(found) {
        match f {
            Some((t, jump)) => {
                let w = f64::from(jump / reference).min(1.0);
                if w >= f64::from(cfg.grid.min_onset_salience) {
                    s.onset = Some(t);
                    s.w = w;
                } else {
                    s.onset = None;
                    s.w = 0.0;
                }
            }
            None => {
                s.onset = None;
                s.w = 0.0;
            }
        }
    }
}

/// Weighted least-squares line `t = a + b k` over points `(k, t, w)`.
fn line_fit(points: &[(i64, f64, f64)]) -> Option<(f64, f64)> {
    let sw: f64 = points.iter().map(|p| p.2).sum();
    if sw <= 0.0 || points.iter().filter(|p| p.2 > 0.0).count() < 2 {
        return None;
    }
    let mk = points.iter().map(|p| p.2 * p.0 as f64).sum::<f64>() / sw;
    let mt = points.iter().map(|p| p.2 * p.1).sum::<f64>() / sw;
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for &(k, t, w) in points {
        let dk = k as f64 - mk;
        sxy += w * dk * (t - mt);
        sxx += w * dk * dk;
    }
    if sxx <= 0.0 {
        return None;
    }
    let b = sxy / sxx;
    Some((mt - b * mk, b))
}

/// Robust line: refit after excluding points further than `outlier` seconds.
fn robust_line(points: &[(i64, f64, f64)], outlier: f64) -> Option<(f64, f64, Vec<bool>)> {
    let (mut a, mut b) = line_fit(points)?;
    let mut inlier = vec![true; points.len()];
    for _ in 0..3 {
        let filtered: Vec<(i64, f64, f64)> = points
            .iter()
            .zip(&inlier)
            .map(|(p, &ok)| if ok { *p } else { (p.0, p.1, 0.0) })
            .collect();
        let Some((na, nb)) = line_fit(&filtered) else {
            break;
        };
        a = na;
        b = nb;
        for (flag, p) in inlier.iter_mut().zip(points) {
            *flag = (p.1 - (a + b * p.0 as f64)).abs() <= outlier;
        }
    }
    Some((a, b, inlier))
}

/// Weighted RMS residual of inliers. When enough beats are strongly supported, only those
/// count: weak attacks (pads, swells) locate less precisely and must not decide the fit.
fn rms_residual(points: &[(i64, f64, f64)], a: f64, b: f64, inlier: &[bool]) -> f64 {
    let strong = points.iter().filter(|p| p.2 >= STRONG_SUPPORT).count();
    let floor = if strong >= 8 {
        STRONG_SUPPORT
    } else {
        f64::MIN_POSITIVE
    };
    let (mut s, mut w) = (0.0, 0.0);
    for (p, &ok) in points.iter().zip(inlier) {
        if ok && p.2 >= floor {
            let r = p.1 - (a + b * p.0 as f64);
            s += p.2 * r * r;
            w += p.2;
        }
    }
    if w > 0.0 { (s / w).sqrt() } else { 0.0 }
}

/// A fitted stretch of beat indices `[lo, hi]` (positions in the grid vector).
#[derive(Clone, Copy, Debug)]
struct Piece {
    lo: usize,
    hi: usize,
    line: Option<(f64, f64)>,
    rms: f64,
}

/// Fits the grid: straight lines where they explain the attacks, local quadratics elsewhere.
/// `model_beats`: the beats came from a model, whose placement of a sparse stretch is trusted
/// over a line from elsewhere in the track.
fn fit(grid: &mut [Slot], cfg: &AnalysisConfig, model_beats: bool) {
    if grid.is_empty() {
        return;
    }
    let outlier = f64::from(cfg.grid.outlier_ms) / 1e3;
    let max_rms = f64::from(cfg.grid.segment_max_residual_ms) / 1e3;
    let min_beats = cfg.grid.segment_min_beats as usize;
    let points: Vec<(i64, f64, f64)> = grid
        .iter()
        .map(|s| (s.k, s.onset.unwrap_or(s.t), s.w))
        .collect();
    let mut pieces = Vec::new();
    split(
        &points,
        0,
        grid.len() - 1,
        outlier,
        max_rms,
        min_beats,
        &mut pieces,
    );
    // A varying stretch with little strong support (beatless or sparse) borrows the nearest
    // line instead of following weak, imprecise attacks.
    let weakly_supported = |p: &Piece| {
        points[p.lo..=p.hi]
            .iter()
            .filter(|q| q.2 >= STRONG_SUPPORT)
            .count()
            < 8
    };
    let nearest_line = |i: usize| -> Option<(f64, f64)> {
        pieces
            .iter()
            .filter_map(|p| p.line.map(|l| (p, l)))
            .min_by_key(|(p, _)| {
                if i < p.lo {
                    p.lo - i
                } else {
                    i.saturating_sub(p.hi)
                }
            })
            .map(|(_, l)| l)
    };
    // With a model's beats, a weakly supported stretch borrows the line only if its own
    // attacks, imprecise as they are, roughly agree with it, or if it has almost none: an intro
    // in its own time (rubato, another tempo) must follow its attacks. The DSP tracker's beats
    // can sit on off-beat hats in such stretches, so with it the line always wins.
    let weak_agrees = |p: &Piece| -> bool {
        if !model_beats {
            return true;
        }
        let Some((a, b)) = nearest_line(p.lo).or_else(|| nearest_line(p.hi)) else {
            return false;
        };
        let residuals: Vec<f64> = points[p.lo..=p.hi]
            .iter()
            .filter(|q| q.2 > 0.0)
            .map(|q| (q.1 - (a + b * q.0 as f64)).abs())
            .collect();
        if residuals.len() < MIN_LINE_SUPPORT {
            return true;
        }
        let within = residuals
            .iter()
            .filter(|r| **r <= WEAK_AGREEMENT_FACTOR * outlier)
            .count();
        within as f64 >= WEAK_AGREEMENT_SHARE * residuals.len() as f64
    };
    // A varying stretch that the neighbouring line explains anyway (its strongly supported
    // beats sit within tolerance of it) is part of that line: often the "variation" is just a
    // few bad snaps near the end of the track.
    let neighbour_fits = |p: &Piece| -> bool {
        let Some((a, b)) = nearest_line(p.lo).or_else(|| nearest_line(p.hi)) else {
            return false;
        };
        let strong: Vec<f64> = points[p.lo..=p.hi]
            .iter()
            .filter(|q| q.2 >= STRONG_SUPPORT)
            .map(|q| (q.1 - (a + b * q.0 as f64)).abs())
            .collect();
        if strong.is_empty() {
            return weak_agrees(p);
        }
        let within = strong.iter().filter(|r| **r <= outlier).count();
        within * 10 >= strong.len() * 9
    };
    let fitted: Vec<f64> = (0..grid.len())
        .map(|i| {
            let piece = pieces.iter().find(|p| p.lo <= i && i <= p.hi);
            match piece {
                Some(Piece {
                    line: Some((a, b)), ..
                }) => a + b * grid[i].k as f64,
                Some(p) if (weakly_supported(p) && weak_agrees(p)) || neighbour_fits(p) => {
                    match nearest_line(i) {
                        Some((a, b)) => a + b * grid[i].k as f64,
                        None => local_quadratic(&points, i, outlier).unwrap_or(grid[i].t),
                    }
                }
                _ => local_quadratic(&points, i, outlier).unwrap_or(grid[i].t),
            }
        })
        .collect();
    for (s, t) in grid.iter_mut().zip(fitted) {
        s.t = t;
    }
}

/// A line whose residual is above `segment_max_residual_ms` is still kept when the residual is
/// jitter: dense arrangements and sung syllables near the beat move each snapped attack a
/// little, independently. A drifting or wobbling tempo moves neighbouring beats together, which
/// shows as correlation between consecutive residuals. Lag-one autocorrelation below this is
/// jitter.
const JITTER_MAX_AUTOCORRELATION: f64 = 0.3;
/// Jitter is accepted up to this residual, in seconds.
const JITTER_MAX_RMS_S: f64 = 0.004;
/// With jitter, scattered mis-snaps (onto hats between the beats) may leave up to this share of
/// supported beats as outliers; a run of them still means a tempo change.
const JITTER_MIN_INLIERS: f64 = 0.8;
/// Weak attacks (pads, voices) agree with a line when this share of them lies within
/// `WEAK_AGREEMENT_FACTOR` times the outlier distance of it.
const WEAK_AGREEMENT_SHARE: f64 = 0.6;
/// See `WEAK_AGREEMENT_SHARE`: weak attacks locate less precisely than drums.
const WEAK_AGREEMENT_FACTOR: f64 = 2.0;

/// Lag-one autocorrelation of the residuals of strongly supported inliers, in beat order.
fn residual_autocorrelation(points: &[(i64, f64, f64)], a: f64, b: f64, inlier: &[bool]) -> f64 {
    let r: Vec<f64> = points
        .iter()
        .zip(inlier)
        .filter(|(p, ok)| **ok && p.2 >= STRONG_SUPPORT)
        .map(|(p, _)| p.1 - (a + b * p.0 as f64))
        .collect();
    let e0: f64 = r.iter().map(|x| x * x).sum();
    if r.len() < 8 || e0 <= 0.0 {
        return 1.0;
    }
    r.windows(2).map(|w| w[0] * w[1]).sum::<f64>() / e0
}

/// Best place to split `[lo, hi]` in two (both sides at least `min_beats`), with its cost.
fn best_cut(
    points: &[(i64, f64, f64)],
    lo: usize,
    hi: usize,
    outlier: f64,
    min_beats: usize,
) -> Option<(usize, f64)> {
    // Truncated quadratic: outliers cost as much as a residual at the outlier limit, so a split
    // that leaves a whole tempo region as "outliers" is not free.
    let cost = |a: usize, b: usize| -> f64 {
        let s = &points[a..=b];
        match robust_line(s, outlier) {
            Some((la, lb, _)) => s
                .iter()
                .filter(|p| p.2 > 0.0)
                .map(|p| {
                    let r = p.1 - (la + lb * p.0 as f64);
                    p.2 * (r * r).min(outlier * outlier)
                })
                .sum(),
            None => 0.0,
        }
    };
    let mut best: Option<(usize, f64)> = None;
    for cut in (lo + min_beats)..=(hi + 1).saturating_sub(min_beats) {
        let c = cost(lo, cut - 1) + cost(cut, hi);
        if best.is_none_or(|(_, bc)| c < bc) {
            best = Some((cut, c));
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
fn split(
    points: &[(i64, f64, f64)],
    lo: usize,
    hi: usize,
    outlier: f64,
    max_rms: f64,
    min_beats: usize,
    out: &mut Vec<Piece>,
) {
    let len = hi + 1 - lo;
    let slice = &points[lo..=hi];
    let strong = slice.iter().filter(|p| p.2 >= STRONG_SUPPORT).count();
    let weighted = slice.iter().filter(|p| p.2 > 0.0).count();
    let splittable = len >= 2 * min_beats && weighted >= 2 * min_beats.min(8);
    let cut = if splittable {
        best_cut(points, lo, hi, outlier, min_beats)
    } else {
        None
    };
    if let Some((a, b, inlier)) = robust_line(slice, outlier).filter(|_| strong >= MIN_LINE_SUPPORT)
    {
        let rms = rms_residual(slice, a, b, &inlier);
        let inliers = inlier
            .iter()
            .zip(slice)
            .filter(|(ok, p)| **ok && p.2 > 0.0)
            .count();
        // Scattered outliers are mis-snapped beats; a run of supported beats off the line is
        // a tempo change that this line does not describe.
        let mut run = 0usize;
        let mut longest_run = 0usize;
        for (ok, p) in inlier.iter().zip(slice) {
            // Only strongly supported beats can signal a tempo change; weak attacks (pads,
            // swells) that miss the line are exactly what the robust fit is meant to ignore.
            if p.2 < STRONG_SUPPORT {
                continue;
            }
            if *ok {
                run = 0;
            } else {
                run += 1;
                longest_run = longest_run.max(run);
            }
        }
        let tight = rms <= max_rms && inliers * 10 >= weighted * 9;
        let jitter = rms <= JITTER_MAX_RMS_S
            && inliers as f64 >= JITTER_MIN_INLIERS * weighted as f64
            && residual_autocorrelation(slice, a, b, &inlier) < JITTER_MAX_AUTOCORRELATION;
        if (tight || jitter) && longest_run < MAX_OUTLIER_RUN {
            out.push(Piece {
                lo,
                hi,
                line: Some((a, b)),
                rms,
            });
            return;
        }
    }
    match cut {
        Some((cut, _)) => {
            split(points, lo, cut - 1, outlier, max_rms, min_beats, out);
            split(points, cut, hi, outlier, max_rms, min_beats, out);
        }
        None => out.push(Piece {
            lo,
            hi,
            line: None,
            rms: f64::NAN,
        }),
    }
}

/// Local weighted quadratic fit around position `i`, evaluated at its beat index.
fn local_quadratic(points: &[(i64, f64, f64)], i: usize, outlier: f64) -> Option<f64> {
    let k0 = points[i].0;
    let lo = i.saturating_sub(LOCAL_HALF_WIDTH as usize);
    let hi = (i + LOCAL_HALF_WIDTH as usize).min(points.len() - 1);
    let local: Vec<(f64, f64, f64)> = points[lo..=hi]
        .iter()
        .filter(|p| p.2 > 0.0)
        .map(|p| {
            let x = (p.0 - k0) as f64;
            let tri = (1.0 - (x.abs() / (LOCAL_HALF_WIDTH + 1) as f64).powi(3)).powi(3);
            (x, p.1, p.2 * tri)
        })
        .collect();
    // At the edges of the grid the window is one-sided; a quadratic would extrapolate its
    // curvature, so fit a line instead.
    let one_sided =
        i < LOCAL_HALF_WIDTH as usize || i + (LOCAL_HALF_WIDTH as usize) >= points.len();
    if one_sided && local.len() >= 2 {
        let pts: Vec<(i64, f64, f64)> = local.iter().map(|&(x, t, w)| (x as i64, t, w)).collect();
        if let Some((a, _)) = line_fit(&pts) {
            return Some(a);
        }
    }
    if local.len() < 4 {
        // Too few attacks nearby: fall back to a line over a wider neighbourhood.
        let lo = i.saturating_sub(4 * LOCAL_HALF_WIDTH as usize);
        let hi = (i + 4 * LOCAL_HALF_WIDTH as usize).min(points.len() - 1);
        let (a, b, _) = robust_line(&points[lo..=hi], outlier)?;
        return Some(a + b * k0 as f64);
    }
    // Solve the 3x3 normal equations for t = c0 + c1 x + c2 x^2 (value at x = 0 is c0).
    let mut m = [[0.0f64; 4]; 3];
    for &(x, t, w) in &local {
        let v = [1.0, x, x * x];
        for r in 0..3 {
            for c in 0..3 {
                m[r][c] += w * v[r] * v[c];
            }
            m[r][3] += w * v[r] * t;
        }
    }
    solve3(m).map(|c| c[0])
}

// Gaussian elimination on an augmented 3x4 matrix; indices are the algorithm.
#[allow(clippy::needless_range_loop)]
fn solve3(mut m: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let pivot = (col..3).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        if m[pivot][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, pivot);
        for r in 0..3 {
            if r != col {
                let f = m[r][col] / m[col][col];
                for c in col..4 {
                    m[r][c] -= f * m[col][c];
                }
            }
        }
    }
    Some([m[0][3] / m[0][0], m[1][3] / m[1][1], m[2][3] / m[2][2]])
}

/// Downbeat evidence of the raw beat nearest `t` within `radius` seconds.
fn nearest_evidence(times: &[f64], evidence: &[f32], t: f64, radius: f64) -> f32 {
    let i = times.partition_point(|&x| x < t);
    [i.checked_sub(1), Some(i)]
        .into_iter()
        .flatten()
        .filter(|&j| j < times.len() && (times[j] - t).abs() <= radius)
        .map(|j| evidence.get(j).copied().unwrap_or(0.0))
        .fold(0.0, f32::max)
}

struct Vote {
    phase: i64,
    margin: f32,
}

/// Confidence-weighted vote for the downbeat phase modulo `modulus`. Each group of `modulus`
/// consecutive beats votes for the position of its strongest evidence, weighted by how
/// decisive that group is; groups without evidence do not vote.
fn vote(grid: &[Slot], modulus: i64, cfg: &AnalysisConfig) -> Vote {
    let mut totals = vec![0.0f32; modulus as usize];
    let Some(first) = grid.first() else {
        return Vote {
            phase: 0,
            margin: 0.0,
        };
    };
    let base = first.k - first.k.rem_euclid(modulus);
    let mut groups: std::collections::BTreeMap<i64, Vec<(i64, f32)>> = Default::default();
    for s in grid {
        groups
            .entry((s.k - base).div_euclid(modulus))
            .or_default()
            .push((s.k.rem_euclid(modulus), s.downbeat));
    }
    for members in groups.values() {
        if members.len() < modulus as usize {
            continue;
        }
        let mut sorted: Vec<f32> = members.iter().map(|m| m.1).collect();
        sorted.sort_by(|a, b| b.total_cmp(a));
        let (best, second) = (sorted[0], sorted.get(1).copied().unwrap_or(0.0));
        let decisiveness = best - second;
        if best < cfg.meter.min_bar_confidence || decisiveness <= 0.0 {
            continue;
        }
        if let Some(&(phase, _)) = members.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
            totals[phase as usize] += decisiveness;
        }
    }
    let sum: f32 = totals.iter().sum();
    if sum <= 0.0 {
        return Vote {
            phase: 0,
            margin: 0.0,
        };
    }
    let mut order: Vec<usize> = (0..totals.len()).collect();
    order.sort_by(|&a, &b| totals[b].total_cmp(&totals[a]));
    let margin = (totals[order[0]] - totals.get(order[1]).copied().unwrap_or(0.0)) / sum;
    // A handful of weakly decisive bars makes any margin unconvincing.
    let support = (sum / 4.0).min(1.0);
    Vote {
        phase: order[0] as i64,
        margin: margin * support,
    }
}

/// Maps a vote margin to meter confidence: below `min_margin` the result stays under 0.5;
/// a decisive vote maps to 0.5..1.
fn calibrate_margin(margin: f32, min_margin: f32) -> f32 {
    if min_margin <= 0.0 {
        return margin.clamp(0.0, 1.0);
    }
    if margin < min_margin {
        0.5 * margin / min_margin
    } else {
        0.5 + 0.5 * (margin - min_margin) / (1.0 - min_margin).max(1e-6)
    }
}

/// Reports the fitted pieces as segments.
fn segments_of(grid: &[Slot], cfg: &AnalysisConfig) -> Vec<GridSegment> {
    let outlier = f64::from(cfg.grid.outlier_ms) / 1e3;
    let max_rms = f64::from(cfg.grid.segment_max_residual_ms) / 1e3;
    let points: Vec<(i64, f64, f64)> = grid
        .iter()
        .map(|s| (s.k, s.onset.unwrap_or(s.t), s.w))
        .collect();
    let mut pieces = Vec::new();
    if !grid.is_empty() {
        split(
            &points,
            0,
            grid.len() - 1,
            outlier,
            max_rms,
            cfg.grid.segment_min_beats as usize,
            &mut pieces,
        );
    }
    pieces
        .iter()
        .map(|p| {
            let span = grid[p.hi].t - grid[p.lo].t;
            let steps = (grid[p.hi].k - grid[p.lo].k).max(1) as f64;
            let bpm = match p.line {
                Some((_, b)) if b > 0.0 => 60.0 / b,
                _ => 60.0 * steps / span.max(1e-9),
            };
            GridSegment {
                first_beat: p.lo as u32,
                last_beat: p.hi as u32,
                bpm,
                rms_residual_ms: if p.rms.is_finite() {
                    (p.rms * 1e3) as f32
                } else {
                    residual_ms(&grid[p.lo..=p.hi])
                },
                constant_tempo: p.line.is_some(),
            }
        })
        .collect()
}

fn residual_ms(slots: &[Slot]) -> f32 {
    let (mut s, mut n) = (0.0, 0.0);
    for slot in slots {
        if let Some(o) = slot.onset
            && slot.w > 0.0
        {
            s += (o - slot.t).powi(2);
            n += 1.0;
        }
    }
    if n > 0.0 {
        ((s / n).sqrt() * 1e3) as f32
    } else {
        0.0
    }
}

/// Tempo: beat-weighted median of constant-tempo segments, else the median interval.
fn global_bpm(grid: &[Slot], segments: &[GridSegment]) -> f64 {
    let mut weighted: Vec<(f64, u32)> = segments
        .iter()
        .filter(|s| s.constant_tempo)
        .map(|s| (s.bpm, s.last_beat - s.first_beat + 1))
        .collect();
    if !weighted.is_empty() {
        weighted.sort_by(|a, b| a.0.total_cmp(&b.0));
        let total: u32 = weighted.iter().map(|w| w.1).sum();
        let mut acc = 0;
        for (bpm, n) in &weighted {
            acc += n;
            if acc * 2 >= total {
                return *bpm;
            }
        }
    }
    period_from_slots(grid).map_or(0.0, |p| 60.0 / p)
}

/// Fraction of attack-supported beats that agree with the grid, scaled down when few beats
/// are supported.
fn grid_stability(grid: &[Slot], cfg: &AnalysisConfig) -> f32 {
    let outlier = f64::from(cfg.grid.outlier_ms) / 1e3;
    let supported: Vec<&Slot> = grid.iter().filter(|s| s.w > 0.0).collect();
    if supported.is_empty() {
        return 0.0;
    }
    let agree = supported
        .iter()
        .filter(|s| s.onset.is_some_and(|o| (o - s.t).abs() <= outlier))
        .count();
    let coverage = (supported.len() as f32 / 16.0).min(1.0);
    agree as f32 / supported.len() as f32 * coverage
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indices_survive_missing_and_spurious_beats() {
        // 0.5 s period; beat 3 missing, a spurious beat at 2.2 s.
        let times = [0.0, 0.5, 1.0, 2.0, 2.2, 2.5, 3.0, 3.5, 4.0, 4.5];
        let slots = assign_indices(&times, &[], 0.5);
        let ks: Vec<i64> = slots.iter().map(|s| s.k).collect();
        assert_eq!(ks, vec![0, 1, 2, 4, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn local_quadratic_is_exact_on_a_parabola() {
        let points: Vec<(i64, f64, f64)> = (0..40)
            .map(|k| (k, 0.5 * k as f64 + 0.001 * (k * k) as f64, 1.0))
            .collect();
        let t = local_quadratic(&points, 20, 0.01).unwrap();
        assert!((t - (10.0 + 0.4)).abs() < 1e-9, "{t}");
    }

    #[test]
    fn margin_calibration() {
        assert!(calibrate_margin(0.1, 0.3) < 0.5);
        assert!((calibrate_margin(0.3, 0.3) - 0.5).abs() < 1e-6);
        assert!((calibrate_margin(1.0, 0.3) - 1.0).abs() < 1e-6);
    }
}

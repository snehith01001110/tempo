//! Writing the lanes the templates do not use yet (M10 EN-04), and gain staging for several
//! decks at once.
//!
//! The engine has had mid and high EQ, filter resonance, an echo on every deck, a pitch lane
//! that may move and a master gain since M2; the templates write none of them. These helpers
//! write them into a compiled clip's lanes (or the master's), so a template can (TX-02 and
//! later decide when). Each takes output samples and the lane's own units, as
//! [`dj_core::timeline::DeckLanes`] documents them.
//!
//! [`stage_gain`] is used by every compile: where more than two decks sound at once, it lowers
//! the master gain by what the predicted levels add up to beyond one deck and a margin, so
//! the limiter is not left to hold a tease or a double drop down for seconds.

use dj_core::config::GainStagingConfig;
use dj_core::ids::TrackId;
use dj_core::timeline::{AutomationLane, CurveShape, DeckLanes, LanePoint, MasterLanes, Timeline};

/// Puts a point on `lane` (made if absent), keeping the points in time order; a point already
/// at `at` is replaced.
pub fn put(lane: &mut Option<AutomationLane>, at: u64, value: f32, shape: CurveShape) {
    let lane = lane.get_or_insert_with(|| AutomationLane { points: Vec::new() });
    let point = LanePoint { at, value, shape };
    match lane.points.binary_search_by(|p| p.at.cmp(&at)) {
        Ok(i) => lane.points[i] = point,
        Err(i) => lane.points.insert(i, point),
    }
}

/// A move on `lane`: `from.1` at output sample `from.0`, moving with `shape` to `to.1` at
/// `to.0`, held after.
pub fn ramp(
    lane: &mut Option<AutomationLane>,
    from: (u64, f32),
    to: (u64, f32),
    shape: CurveShape,
) {
    put(lane, from.0, from.1, shape);
    put(lane, to.0.max(from.0), to.1, CurveShape::Hold);
}

/// An isolator band the templates do not move yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    /// The mid band (between `engine.eq.low_mid_hz` and `engine.eq.mid_high_hz`).
    Mid,
    /// The high band (above `engine.eq.mid_high_hz`).
    High,
}

/// Moves an isolator band's gain (linear, 0 kills it, 1 is unity) from `from` to `to`.
pub fn eq(lanes: &mut DeckLanes, band: Band, from: (u64, f32), to: (u64, f32), shape: CurveShape) {
    let lane = match band {
        Band::Mid => &mut lanes.eq_mid,
        Band::High => &mut lanes.eq_high,
    };
    ramp(lane, from, to, shape);
}

/// Moves the filters' resonance (Q; 0.707 has no peak) from `from` to `to`, linearly. It
/// shapes both the high-pass and the low-pass filter, whichever is in use.
pub fn resonance(lanes: &mut DeckLanes, from: (u64, f32), to: (u64, f32)) {
    ramp(&mut lanes.filter_q, from, to, CurveShape::Linear);
}

/// An echo on the deck: from output sample `from` the send rises linearly from nothing to
/// `send` at `full`, then holds, with `feedback` and a delay of `delay_samples` (the engine's
/// echo needs its delay wherever the send is present). Any deck may echo: the outgoing one
/// into its exit, the incoming one into its entry.
pub fn echo(
    lanes: &mut DeckLanes,
    (from, full): (u64, u64),
    send: f32,
    feedback: f32,
    delay_samples: f32,
) {
    put(
        &mut lanes.echo_delay_samples,
        from,
        delay_samples.max(1.0),
        CurveShape::Hold,
    );
    put(&mut lanes.echo_feedback, from, feedback, CurveShape::Hold);
    ramp(
        &mut lanes.echo_send,
        (from, 0.0),
        (full, send),
        CurveShape::Linear,
    );
}

/// A pitch that moves: `from.1` semitones at `from.0`, gliding linearly to `to.1` at `to.0`
/// (the engine follows it block by block through the time-stretcher).
pub fn pitch_glide(lanes: &mut DeckLanes, from: (u64, f32), to: (u64, f32)) {
    ramp(&mut lanes.pitch_semitones, from, to, CurveShape::Linear);
}

/// Moves the master gain (linear, before the limiter) from `from` to `to`.
pub fn master_gain(master: &mut MasterLanes, from: (u64, f32), to: (u64, f32), shape: CurveShape) {
    ramp(&mut master.gain, from, to, shape);
}

/// A track's short-term loudness (3 s, LUFS) around source time `t`, from its analysis; the
/// planner's predicted level before the track's trim.
pub fn short_term_lufs(loudness: &dj_core::analysis::Loudness, t: f64) -> Option<f64> {
    let n = loudness.short_term_lufs.len();
    if n == 0 || loudness.short_term_hop_s <= 0.0 {
        return None;
    }
    // Entry i covers the 3 s ending at (i + 1) × hop.
    let i = (((t + 1.5) / loudness.short_term_hop_s).round() as i64 - 1).clamp(0, n as i64 - 1);
    Some(f64::from(loudness.short_term_lufs[i as usize]))
}

/// Gain stages `timeline` from the predicted levels: `level(track, source_s)` is a track's
/// short-term loudness at a source time (before its trim; `None` where unknown, counted at
/// `cfg.unknown_lufs`). Every `cfg.step_s` the clips sounding are summed by power, each at its
/// trim and fader; where more than two sound, the master gain comes down by what the sum
/// exceeds the loudest of them by, beyond `cfg.allowance_db`. The gain is down `cfg.attack_s`
/// before it is needed and comes back up at `cfg.release_db_per_s`. Where at most two decks
/// sound nothing changes, so sets of two-deck transitions compile as before. A timeline that
/// already has a master gain lane is left as it is. Returns the deepest cut, dB (0 for none).
pub fn stage_gain(
    timeline: &mut Timeline,
    level: &dyn Fn(TrackId, f64) -> Option<f64>,
    cfg: &GainStagingConfig,
) -> f64 {
    if timeline.master.gain.is_some() || timeline.clips.len() < 3 {
        return 0.0;
    }
    let crowded = crowded_spans(timeline);
    let (Some(&(first, _)), Some(&(_, end))) = (crowded.first(), crowded.last()) else {
        return 0.0;
    };
    let sr = f64::from(timeline.sample_rate_hz);
    let step = ((cfg.step_s * sr).round() as u64).max(1);
    // Steps from a little before the first crowded span (room for the attack).
    let ahead = ((cfg.attack_s / cfg.step_s).ceil() as usize).max(1);
    let base = first.saturating_sub((ahead as u64 + 1) * step);
    // The cut each step needs, dB (positive); only where three or more clips overlap.
    let steps = ((end - base) / step + 2) as usize;
    let mut need = vec![0.0f64; steps];
    for (k, cut) in need.iter_mut().enumerate() {
        let t = base + k as u64 * step;
        if !crowded.iter().any(|&(a, b)| a <= t && t < b) {
            continue;
        }
        let (mut sum, mut loudest, mut sounding) = (0.0f64, f64::NEG_INFINITY, 0usize);
        for clip in &timeline.clips {
            let Some(source) = clip.warp.source_at(t) else {
                continue;
            };
            let fader = clip
                .lanes
                .gain
                .as_ref()
                .and_then(|l| l.value_at(t))
                .unwrap_or(1.0);
            if fader <= SILENT {
                continue;
            }
            let l = level(clip.media.track_id, source / sr).unwrap_or(f64::from(cfg.unknown_lufs))
                + f64::from(clip.trim_db)
                + 20.0 * f64::from(fader).log10();
            sum += 10f64.powf(l / 10.0);
            loudest = loudest.max(l);
            sounding += 1;
        }
        if sounding > 2 {
            *cut = (10.0 * sum.log10() - loudest - f64::from(cfg.allowance_db)).max(0.0);
        }
    }
    let deepest = need.iter().copied().fold(0.0f64, f64::max);
    if deepest <= 0.0 {
        return 0.0;
    }
    // Room after the last crowded step for the gain to come all the way back.
    let rise = f64::from(cfg.release_db_per_s) * cfg.step_s;
    need.resize(steps + (deepest / rise).ceil() as usize + 1, 0.0);
    let steps = need.len();
    // Down before it is needed: the deepest cut within the attack ahead.
    let mut staged: Vec<f64> = (0..steps)
        .map(|k| {
            need[k..(k + ahead + 1).min(steps)]
                .iter()
                .copied()
                .fold(0.0, f64::max)
        })
        .collect();
    // Back up no faster than the release.
    for k in 1..steps {
        staged[k] = staged[k].max(staged[k - 1] - rise);
    }
    // One point where the gain starts to move and one where it settles.
    let gain = |db: f64| 10f64.powf(-db / 20.0) as f32;
    let mut points: Vec<LanePoint> = Vec::new();
    for k in 0..steps {
        let changes = |a: usize, b: usize| (staged[a] - staged[b]).abs() > 1e-6;
        let before = k > 0 && changes(k, k - 1);
        let after = k + 1 < steps && changes(k + 1, k);
        if k == 0 || before || after {
            points.push(LanePoint {
                at: base + k as u64 * step,
                value: gain(staged[k]),
                shape: CurveShape::Linear,
            });
        }
    }
    timeline.master.gain = Some(AutomationLane { points });
    deepest
}

/// The output spans, in order, where at least three clips' warp spans overlap.
fn crowded_spans(timeline: &Timeline) -> Vec<(u64, u64)> {
    let mut events: Vec<(u64, i32)> = timeline
        .clips
        .iter()
        .filter_map(|c| c.warp.span())
        .flat_map(|(a, b)| [(a, 1), (b, -1)])
        .collect();
    // Ends before starts at the same sample: touching clips do not overlap.
    events.sort_unstable();
    let (mut open, mut from, mut spans) = (0i32, 0u64, Vec::new());
    for (at, delta) in events {
        let before = open;
        open += delta;
        if before < 3 && open >= 3 {
            from = at;
        } else if before >= 3 && open < 3 && at > from {
            spans.push((from, at));
        }
    }
    spans
}

/// A fader at or below this is silent for staging (−60 dB).
const SILENT: f32 = 0.001;

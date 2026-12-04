//! Transition templates: which techniques a pair allows, with what parameters, at what cost.
//!
//! Every template is tried at the best few exit points of A and entry points of B: from the mix
//! map when analysis made one (phrase starts, never in a fade-out, ranked by level and
//! position), else from the cues. Each option pays for leaving A, or landing on B, below body
//! level (`level_cost`). The cheapest
//! feasible option wins; `PlainCrossfade` is always feasible, so a pair always has a plan.

use dj_core::analysis::{CueKind, MixCapability};
use dj_core::config::PlannerConfig;
use dj_core::transition::{
    EchoParams, FilterParams, SwapPoint, TechniqueParams, TemplateKind, TempoPlan, TransitionSpec,
};

use crate::clock::SyncClock;
use crate::harmony::{key_cost, shifted};
use crate::predict::predict;
use crate::tempo::{SyncClass, match_tempo};
use crate::track::Prepared;

/// Tolerance when comparing times, in seconds.
const EPS_S: f64 = 1e-6;
/// Cue score given to a phrase start that is not one of the track's cues.
const PLAIN_PHRASE_SCORE: f64 = 0.3;
/// In a skip, how much of an exit's score is earliness (the rest is the level before it):
/// sooner is only a mild preference.
const SKIP_SOONER_SHARE: f64 = 0.3;
/// Span over which a song's level before and after a transition is judged, seconds (S3, S4).
const LEVEL_SPAN_S: f64 = 8.0;
/// Preferred synced blend length; others cost a little more per octave of difference.
const PREFERRED_BLEND_BEATS: f64 = 32.0;
const LENGTH_PREFERENCE_COST: f64 = 0.05;

/// What the planner knows when choosing how to go from A to B.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PairInput<'a> {
    /// Outgoing track.
    pub(crate) a: &'a Prepared,
    /// Pitch shift A is playing with.
    pub(crate) a_pitch: i8,
    /// A's time from which A is free: its own entry transition (and any ramp) is over.
    pub(crate) a_free_from_s: f64,
    /// Incoming track.
    pub(crate) b: &'a Prepared,
    /// Use the express (skip) variants.
    pub(crate) express: bool,
    /// Restrict A's pivot to this window of A's time (skip), instead of A's mix-out cues.
    pub(crate) window: Option<(f64, f64)>,
}

/// A chosen transition.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Choice {
    /// The transition.
    pub(crate) spec: TransitionSpec,
    /// Transition cost (template, key, cues, overlap).
    pub(crate) cost: f64,
    /// `cost` by part (tempo and energy are zero here: they belong to the sequence).
    pub(crate) parts: CostParts,
    /// B's time from which B is free.
    pub(crate) b_free_from_s: f64,
    /// Relative tempo gap after half/double matching (`None` without both grids).
    pub(crate) tempo_gap: Option<f64>,
    /// Its prediction comes within `variety.safety_margin` of a gate (TX-03): variety does not
    /// prefer it over a cheaper option.
    pub(crate) risky: bool,
}

/// A step's cost by part, so a screen or a report can say why the DJ chose it (HU-04). The
/// parts sum to the step's cost.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    serde::Serialize,
    serde::Deserialize,
    schemars::JsonSchema,
)]
pub struct CostParts {
    /// The technique's own cost, its length preference and any pitch-shift penalty.
    pub technique: f64,
    /// How well the keys go together over the overlap.
    pub key: f64,
    /// How good the exit and entry moments are (phrase starts, cues).
    pub moment: f64,
    /// Two bodies (or two vocals) playing over each other.
    pub overlap: f64,
    /// Each song's level just before it changes and just after it is alone, below its body.
    pub level: f64,
    /// The predicted hole beyond its tolerance.
    pub predicted_hole: f64,
    /// The predicted jump beyond its tolerance.
    pub predicted_jump: f64,
    /// The tempo gap between the songs.
    pub tempo: f64,
    /// Distance from the set's energy arc, any drop it does not ask for, and a step between
    /// the songs' body levels beyond its tolerance (V6).
    pub energy: f64,
    /// The predicted bass clash beyond its tolerance, and the gate cost for each gate the
    /// prediction fails: S5 (bass clash) and the key clash (TX-01).
    #[serde(default)]
    pub predicted_gates: f64,
    /// Variety and pacing (TX-03): repeating a family or a variant just used, a moment over
    /// the budget, less the family's wow (negative when the wow outweighs the rest).
    #[serde(default)]
    pub variety: f64,
}

impl CostParts {
    /// The parts added up.
    pub fn total(&self) -> f64 {
        self.technique
            + self.key
            + self.moment
            + self.overlap
            + self.level
            + self.predicted_hole
            + self.predicted_jump
            + self.predicted_gates
            + self.tempo
            + self.energy
            + self.variety
    }
}

#[derive(Clone, Copy, Debug)]
struct Point {
    bar: Option<i32>,
    time: f64,
    score: f64,
}

/// The cheapest feasible transition from A to B.
pub(crate) fn best(p: &PairInput<'_>, cfg: &PlannerConfig) -> Choice {
    search(p, cfg, Best::default())
}

/// The cheapest feasible option of each technique from A to B, cheapest first (HU-04). Slower
/// than [`best`]: options are pruned per technique, not against the best overall.
pub(crate) fn per_technique(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<Choice> {
    let out = Best {
        per_technique: Some(Vec::new()),
        ..Best::default()
    };
    let mut all = search_all(p, cfg, out);
    all.sort_by(|x, y| x.cost.total_cmp(&y.cost));
    all
}

/// The options the sequencer weighs with what was just played (TX-03): for each family its
/// cheapest option and its cheapest option of another variant, cheapest first. Never empty.
pub(crate) fn options(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<Choice> {
    let out = Best {
        per_technique: Some(Vec::new()),
        alternates: Some(Vec::new()),
        ..Best::default()
    };
    let (fallback, per, alts) = run(p, cfg, out);
    let mut all = per.unwrap_or_default();
    all.extend(alts.unwrap_or_default());
    if all.is_empty() {
        all.push(fallback);
    }
    all.sort_by(|x, y| {
        x.cost
            .total_cmp(&y.cost)
            .then_with(|| x.spec.variant().cmp(&y.spec.variant()))
    });
    all
}

/// Every feasible option from A to B, none pruned, cheapest first (TX-04: the repairs an
/// audition may make are among them). Slower than [`options`]: every option is predicted.
pub(crate) fn all_options(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<Choice> {
    let out = Best {
        all: Some(Vec::new()),
        ..Best::default()
    };
    let gap = match (p.a.bpm(), p.b.bpm()) {
        (Some(a), Some(b)) => Some(match_tempo(a, b, &cfg.tempo).gap),
        _ => None,
    };
    let mut all = run_all(p, cfg, out);
    for c in &mut all {
        c.tempo_gap = gap;
    }
    all.sort_by(|x, y| {
        x.cost
            .total_cmp(&y.cost)
            .then_with(|| x.spec.variant().cmp(&y.spec.variant()))
            .then_with(|| x.spec.outgoing_s.total_cmp(&y.spec.outgoing_s))
            .then_with(|| x.spec.incoming_s.total_cmp(&y.spec.incoming_s))
            .then_with(|| {
                x.spec
                    .pitch_shift_semitones
                    .cmp(&y.spec.pitch_shift_semitones)
            })
    });
    all
}

fn search(p: &PairInput<'_>, cfg: &PlannerConfig, out: Best) -> Choice {
    let (choice, _, _) = run(p, cfg, out);
    choice
}

fn search_all(p: &PairInput<'_>, cfg: &PlannerConfig, out: Best) -> Vec<Choice> {
    let (fallback, per, _) = run(p, cfg, out);
    let mut per = per.unwrap_or_default();
    if per.is_empty() {
        per.push(fallback);
    }
    per
}

/// The cheapest option, and the per-technique and alternate-variant lists when asked for.
type Found = (Choice, Option<Vec<Choice>>, Option<Vec<Choice>>);

fn run(p: &PairInput<'_>, cfg: &PlannerConfig, out: Best) -> Found {
    let (choice, out) = run_into(p, cfg, out);
    let gap = choice.tempo_gap;
    let with_gap = |v: Option<Vec<Choice>>| {
        v.map(|mut v| {
            for c in &mut v {
                c.tempo_gap = gap;
            }
            v
        })
    };
    (
        choice,
        with_gap(out.per_technique),
        with_gap(out.alternates),
    )
}

/// Every option `run` saw, with the fallback when there was none.
fn run_all(p: &PairInput<'_>, cfg: &PlannerConfig, out: Best) -> Vec<Choice> {
    let (choice, out) = run_into(p, cfg, out);
    let all = out.all.unwrap_or_default();
    if all.is_empty() { vec![choice] } else { all }
}

fn run_into(p: &PairInput<'_>, cfg: &PlannerConfig, mut out: Best) -> (Choice, Best) {
    let exits = exits(p, cfg);
    let entries = entries(p.b, cfg);
    let plain_only = p.a.capability == MixCapability::PlainCrossfadeOnly
        || p.b.capability == MixCapability::PlainCrossfadeOnly;
    let tempo = match (p.a.bpm(), p.b.bpm()) {
        (Some(a), Some(b)) => Some(match_tempo(a, b, &cfg.tempo)),
        _ => None,
    };
    if !plain_only {
        if let Some(tm) = tempo
            && p.a.capability == MixCapability::Full
            && p.b.capability == MixCapability::Full
        {
            synced(p, cfg, &exits, &entries, tm.beats_ratio, tm.gap, &mut out);
        }
        unsynced(p, cfg, &exits, &entries, &mut out);
    }
    plain(p, cfg, &exits, &entries, &mut out);
    let gap = tempo.map(|t| t.gap);
    let mut choice = out
        .choice
        .take()
        .unwrap_or_else(|| fallback(p, cfg, &entries));
    choice.tempo_gap = gap;
    (choice, out)
}

#[derive(Default)]
struct Best {
    choice: Option<Choice>,
    /// When set, also the cheapest option of each technique.
    per_technique: Option<Vec<Choice>>,
    /// When set (with `per_technique`), also each technique's cheapest option whose variant
    /// differs from that technique's cheapest (TX-03).
    alternates: Option<Vec<Choice>>,
    /// When set, every option offered, none pruned (TX-04).
    all: Option<Vec<Choice>>,
}

impl Best {
    fn offer(&mut self, choice: Choice) {
        if let Some(all) = self.all.as_mut() {
            all.push(choice.clone());
        }
        let template = choice.spec.template;
        if let Some(per) = self.per_technique.as_mut() {
            let variant = || choice.spec.variant();
            match per.iter_mut().find(|c| c.spec.template == template) {
                Some(c) if choice.cost < c.cost - 1e-12 => {
                    // The old best becomes the alternate if its variant differs.
                    if let Some(alts) = self.alternates.as_mut()
                        && c.spec.variant() != variant()
                    {
                        alts.retain(|a| a.spec.template != template);
                        alts.push(c.clone());
                    }
                    *c = choice.clone();
                }
                Some(c) => {
                    if let Some(alts) = self.alternates.as_mut()
                        && c.spec.variant() != variant()
                    {
                        match alts.iter_mut().find(|a| a.spec.template == template) {
                            Some(a) if choice.cost < a.cost - 1e-12 => *a = choice.clone(),
                            Some(_) => {}
                            None => alts.push(choice.clone()),
                        }
                    }
                }
                None => per.push(choice.clone()),
            }
        }
        if self
            .choice
            .as_ref()
            .is_none_or(|c| choice.cost < c.cost - 1e-12)
        {
            self.choice = Some(choice);
        }
    }

    /// What an option must beat to matter.
    fn bound(&self, spec: &TransitionSpec) -> Option<f64> {
        if self.all.is_some() {
            return None;
        }
        let template = spec.template;
        match &self.per_technique {
            Some(per) => {
                let best = per.iter().find(|c| c.spec.template == template)?;
                match &self.alternates {
                    Some(alts) if best.spec.variant() != spec.variant() => alts
                        .iter()
                        .find(|a| a.spec.template == template)
                        .map(|a| a.cost),
                    _ => Some(best.cost),
                }
            }
            None => self.choice.as_ref().map(|c| c.cost),
        }
    }
}

/// Candidate pivot points on A.
fn exits(p: &PairInput<'_>, cfg: &PlannerConfig) -> Vec<Point> {
    let a = p.a;
    let n = cfg.transitions.cue_candidates as usize;
    let (start, end) = a.audible();
    let Some(analysis) = a.analysis() else {
        return Vec::new();
    };
    if a.grid().is_none() {
        return Vec::new();
    }
    let (lo, hi) = p.window.unwrap_or((p.a_free_from_s.max(start), end));
    if p.window.is_some()
        && !p.express
        && let Some(points) = map_window_exits(p, cfg, lo, hi)
    {
        return points;
    }
    if p.window.is_some() {
        // Skip: earliest phrase starts in the window, then plain downbeats.
        let mut pts: Vec<Point> = a
            .phrase_starts
            .iter()
            .filter_map(|&bar| a.bar_time(bar).map(|t| (bar, t)))
            .filter(|&(_, t)| t >= lo - EPS_S && t <= hi + EPS_S)
            .take(n)
            .map(|(bar, time)| Point {
                bar: Some(bar),
                time,
                score: PLAIN_PHRASE_SCORE,
            })
            .collect();
        if pts.is_empty() {
            pts.extend(
                downbeats_in(a, lo, hi)
                    .into_iter()
                    .take(n)
                    .map(|(bar, time)| Point {
                        bar: Some(bar),
                        time,
                        score: 0.0,
                    }),
            );
        }
        return pts;
    }
    if let Some(points) = map_exits(p, cfg, lo, hi) {
        return points;
    }
    let mut cues: Vec<Point> = analysis
        .cues
        .iter()
        .filter(|c| c.kind == CueKind::MixOut && c.time_s >= lo - EPS_S && c.time_s <= hi)
        .map(|c| Point {
            bar: Some(c.bar),
            time: c.time_s,
            score: f64::from(c.score),
        })
        .collect();
    cues.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    cues.truncate(n);
    if cues.is_empty() {
        // No cue left after A's own entry: the latest phrase starts that leave a bar of music.
        let bar_s = a.beat_period().unwrap_or(0.5) * 4.0;
        let mut late: Vec<Point> = a
            .phrase_starts
            .iter()
            .filter_map(|&bar| a.bar_time(bar).map(|t| (bar, t)))
            .filter(|&(_, t)| t >= lo - EPS_S && t + bar_s <= hi)
            .map(|(bar, time)| Point {
                bar: Some(bar),
                time,
                score: PLAIN_PHRASE_SCORE,
            })
            .collect();
        late.reverse();
        late.truncate(n);
        cues = late;
    }
    cues
}

/// Downbeats of `a` within `[lo, hi]`, in time order.
fn downbeats_in(a: &Prepared, lo: f64, hi: f64) -> Vec<(i32, f64)> {
    a.grid().map_or_else(Vec::new, |g| {
        g.downbeats()
            .filter(|b| b.time_s >= lo - EPS_S && b.time_s <= hi + EPS_S)
            .map(|b| (b.bar, b.time_s))
            .collect()
    })
}

/// Candidate entry points of B.
fn entries(b: &Prepared, cfg: &PlannerConfig) -> Vec<Point> {
    let n = cfg.transitions.cue_candidates as usize;
    let (start, _) = b.audible();
    let fallback = Point {
        bar: None,
        time: start,
        score: PLAIN_PHRASE_SCORE,
    };
    let (Some(analysis), Some(_)) = (b.analysis(), b.grid()) else {
        return vec![fallback];
    };
    if let Some(points) = map_entries(b, cfg) {
        return points;
    }
    let mut cues: Vec<Point> = analysis
        .cues
        .iter()
        .filter(|c| c.kind == CueKind::MixIn)
        .map(|c| Point {
            bar: Some(c.bar),
            time: c.time_s,
            score: f64::from(c.score),
        })
        .collect();
    cues.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    cues.truncate(n);
    if cues.is_empty() {
        cues = b
            .phrase_starts
            .iter()
            .filter_map(|&bar| b.bar_time(bar).map(|t| (bar, t)))
            .filter(|&(_, t)| t >= start - EPS_S)
            .take(n)
            .map(|(bar, time)| Point {
                bar: Some(bar),
                time,
                score: PLAIN_PHRASE_SCORE,
            })
            .collect();
    }
    if cues.is_empty() {
        return vec![fallback];
    }
    cues
}

/// How far a song sits below its body level over 8 s from `t0` towards `t1`, beyond the
/// tolerance, LU (0 without a mix map).
fn deficit(t: &Prepared, t0: f64, t1: f64, cfg: &PlannerConfig) -> f64 {
    let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
    t.level_lu(lo, hi)
        .map_or(0.0, |l| (-l - cfg.selection.level_tolerance_lu).max(0.0))
}

/// The level cost of a transition: the outgoing song over the 8 s before `a_changes_s` (its
/// time when the transition starts changing it) and the incoming one over the 8 s from
/// `b_alone_s` (its time when the outgoing song is gone), each below body level beyond the
/// tolerance (the scorecard's S3 and S4).
fn level_cost(cfg: &PlannerConfig, p: &PairInput<'_>, a_changes_s: f64, b_alone_s: f64) -> f64 {
    cfg.selection.level_weight
        * (deficit(p.a, a_changes_s - LEVEL_SPAN_S, a_changes_s, cfg)
            + deficit(p.b, b_alone_s, b_alone_s + LEVEL_SPAN_S, cfg))
}

/// The cost of the predicted hole and jump (TR-09) and bass clash (TX-01), beyond their
/// tolerances; each predicted gate failure (bass clash, key clash) also pays
/// `predicted_gate_cost`.
fn predicted_cost(
    cfg: &PlannerConfig,
    p: &PairInput<'_>,
    spec: &TransitionSpec,
) -> (f64, f64, f64, bool) {
    let Some(pr) = predict(p.a, p.b, spec, cfg) else {
        return (0.0, 0.0, 0.0, false);
    };
    let sel = &cfg.selection;
    let jump_tolerance = if spec.declarations().moment {
        sel.drop_jump_tolerance_db
    } else {
        sel.jump_tolerance_db
    };
    // The audit's key-clash gate takes the analysed keys at their word, sure or not: keys that
    // clash, both audible longer than the gate allows, fail it.
    let keys_clash = match (
        shifted(p.a.key(), p.a_pitch),
        shifted(p.b.key(), spec.pitch_shift_semitones),
    ) {
        (Some((ka, _)), Some((kb, _))) => ka.relation(kb) == dj_core::music::KeyRelation::Clash,
        _ => false,
    };
    let jump_gate = if spec.declarations().moment {
        sel.drop_jump_gate_db
    } else {
        sel.jump_gate_db
    };
    // Gates the prediction fails with `margin` LU or dB to spare on the loudness gates and
    // `share` of the limit on the time gates.
    let fails = |margin: f64, share: f64| {
        usize::from(pr.bass_clash_beats > sel.bass_clash_max_beats * share)
            + usize::from(keys_clash && pr.both_audible_s > sel.key_clash_max_s * share)
            + usize::from(
                spec.declarations().moment
                    && !lands(p.b, spec.incoming_s, cfg, margin.max(sel.impact_margin)),
            )
            + usize::from(pr.hole_lu > sel.hole_gate_lu - margin)
            + usize::from(pr.jump_db > jump_gate - margin)
    };
    let gate = sel.predicted_gate_cost * fails(sel.gate_margin, 1.0) as f64;
    let risky = fails(cfg.variety.safety_margin, 0.5) > 0;
    (
        sel.hole_weight * (pr.hole_lu - sel.hole_tolerance_lu).max(0.0),
        sel.jump_weight * (pr.jump_db - jump_tolerance).max(0.0),
        sel.bass_clash_weight * (pr.bass_clash_beats - sel.bass_clash_tolerance_beats).max(0.0)
            + gate,
        risky,
    )
}

/// Whether a moment landing on B at `t` meets the scorecard's S16 by B's analysis: its first
/// bar near its body level and its bass back within half a beat. True when B lacks the levels.
fn lands(b: &Prepared, t: f64, cfg: &PlannerConfig, margin: f64) -> bool {
    let sel = &cfg.selection;
    let period = b.beat_period().unwrap_or(0.5);
    let bar = f64::from(b.grid().map_or(4, |g| g.beats_per_bar.max(1))) * period;
    // As the audit measures it: the momentary loudness over the first bar, power-averaged,
    // against the body; within `margin` of the limit counts as missing it.
    let (mut sum, mut n) = (0.0f64, 0usize);
    let mut u = t;
    while u <= t + bar {
        if let Some(m) = b.momentary_db(u) {
            sum += 10f64.powf(m / 10.0);
            n += 1;
        }
        u += 0.1;
    }
    let level = match (n, b.scorecard_body_db()) {
        (0, _) | (_, None) => b
            .level_lu(t, t + bar)
            .is_none_or(|l| l >= -(sel.impact_first_bar_lu - margin)),
        (_, Some(body)) => {
            body - 10.0 * (sum / n as f64).max(1e-12).log10() <= sel.impact_first_bar_lu - margin
        }
    };
    // Back by half a beat: the scorecard allows one, measured in 0.1 s steps.
    let bass = [0.1, 0.5]
        .iter()
        .filter_map(|x| b.bass_db_at(t + x * period))
        .collect::<Vec<_>>();
    level && (bass.is_empty() || bass.iter().any(|&d| d >= -sel.impact_bass_db))
}

/// Offers `choice` with the cost of its predicted hole and jump added. A prediction only adds
/// cost, so an option already dearer than the best so far is not predicted at all.
fn offer(out: &mut Best, cfg: &PlannerConfig, p: &PairInput<'_>, mut choice: Choice) {
    if out
        .bound(&choice.spec)
        .is_some_and(|best| choice.cost >= best - 1e-12)
    {
        return;
    }
    let (hole, jump, gates, risky) = predicted_cost(cfg, p, &choice.spec);
    choice.risky = risky;
    choice.cost += hole + jump + gates;
    choice.parts.predicted_hole = hole;
    choice.parts.predicted_jump = jump;
    choice.parts.predicted_gates = gates;
    out.offer(choice);
}

/// Exit candidates from A's mix map: phrase starts in the later part of A (from
/// `exit_from_fraction` of its span, and after `lo`), never inside a fade-out, best first by
/// level before them and lateness.
fn map_exits(p: &PairInput<'_>, cfg: &PlannerConfig, lo: f64, hi: f64) -> Option<Vec<Point>> {
    let a = p.a;
    let map = a.mix_map()?;
    let (start, end) = a.audible();
    let from = (start + cfg.selection.exit_from_fraction * (end - start)).max(lo);
    let bar_s = a.beat_period().unwrap_or(0.5) * 4.0;
    let mut pts: Vec<Point> = map
        .points
        .iter()
        .filter(|m| !m.in_fade_out && a.is_phrase_start(m.bar))
        .filter(|m| m.time_s >= from - EPS_S && m.time_s + bar_s <= hi)
        .map(|m| {
            let lateness = ((m.time_s - from) / (end - from).max(1e-6)).clamp(0.0, 1.0);
            let level = 1.0
                - (f64::from(-m.before_lu) - cfg.selection.level_tolerance_lu).clamp(0.0, 10.0)
                    / 10.0;
            Point {
                bar: Some(m.bar),
                time: m.time_s,
                score: 0.5 * lateness + 0.5 * level,
            }
        })
        .collect();
    if pts.is_empty() {
        return None;
    }
    pts.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    pts.truncate(cfg.transitions.mix_point_candidates as usize);
    Some(pts)
}

/// Exit candidates for a skip (TR-14): the mix map's phrase starts in the window, never inside
/// a fade-out, best first by the level before them, with sooner mildly preferred.
fn map_window_exits(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    lo: f64,
    hi: f64,
) -> Option<Vec<Point>> {
    let a = p.a;
    let map = a.mix_map()?;
    let mut pts: Vec<Point> = map
        .points
        .iter()
        .filter(|m| !m.in_fade_out && a.is_phrase_start(m.bar))
        .filter(|m| m.time_s >= lo - EPS_S && m.time_s <= hi + EPS_S)
        .map(|m| {
            let earliness = 1.0 - ((m.time_s - lo) / (hi - lo).max(1e-6)).clamp(0.0, 1.0);
            let level = 1.0
                - (f64::from(-m.before_lu) - cfg.selection.level_tolerance_lu).clamp(0.0, 10.0)
                    / 10.0;
            Point {
                bar: Some(m.bar),
                time: m.time_s,
                score: SKIP_SOONER_SHARE * earliness + (1.0 - SKIP_SOONER_SHARE) * level,
            }
        })
        .collect();
    if pts.is_empty() {
        return None;
    }
    pts.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    pts.truncate(cfg.transitions.mix_point_candidates as usize);
    Some(pts)
}

/// Entry candidates from B's mix map: phrase starts in the early part of B (up to
/// `entry_until_fraction` of its span), best first by the level after them and earliness.
fn map_entries(b: &Prepared, cfg: &PlannerConfig) -> Option<Vec<Point>> {
    let map = b.mix_map()?;
    let (start, end) = b.audible();
    let until = start + cfg.selection.entry_until_fraction * (end - start);
    let mut pts: Vec<Point> = map
        .points
        .iter()
        .filter(|m| !m.in_fade_out && b.is_phrase_start(m.bar))
        .filter(|m| m.time_s >= start - EPS_S && m.time_s <= until)
        .map(|m| {
            let earliness = 1.0 - ((m.time_s - start) / (until - start).max(1e-6)).clamp(0.0, 1.0);
            let level = 1.0
                - (f64::from(-m.after_lu) - cfg.selection.level_tolerance_lu).clamp(0.0, 10.0)
                    / 10.0;
            Point {
                bar: Some(m.bar),
                time: m.time_s,
                score: 0.5 * earliness + 0.5 * level,
            }
        })
        .collect();
    if pts.is_empty() {
        return None;
    }
    pts.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    pts.truncate(cfg.transitions.mix_point_candidates as usize);
    Some(pts)
}

fn cue_cost(cfg: &PlannerConfig, exit: &Point, entry: &Point) -> f64 {
    cfg.selection.cue_weight * (1.0 - (exit.score + entry.score) / 2.0).clamp(0.0, 1.0)
}

/// The vocal-clash cost of an overlap: none when both tracks have stems (blends hand vocals
/// over), the vocal-overlap penalty when both sing by their vocal activity, else the
/// body-overlap proxy.
fn body_cost(cfg: &PlannerConfig, p: &PairInput<'_>, exit: &Point, entry: &Point) -> f64 {
    let sel = &cfg.selection;
    if p.a.has_stems() && p.b.has_stems() {
        return 0.0;
    }
    if let (Some(va), Some(vb)) = (p.a.vocal_at(exit.time), p.b.vocal_at(entry.time)) {
        let singing = |v: f32| v >= sel.vocal_activity_threshold;
        return if singing(va) && singing(vb) {
            sel.vocal_overlap_penalty
        } else {
            0.0
        };
    }
    if p.a.is_body(exit.time) && p.b.is_body(entry.time) {
        sel.body_overlap_penalty
    } else {
        0.0
    }
}

fn harmony(cfg: &PlannerConfig, p: &PairInput<'_>, template: TemplateKind, pitch: i8) -> f64 {
    let (key, pitch) = harmony_parts(cfg, p, template, pitch);
    if pitch != 0.0 { key + pitch } else { key }
}

/// The key cost and the pitch-shift penalty of [`harmony`], apart.
fn harmony_parts(
    cfg: &PlannerConfig,
    p: &PairInput<'_>,
    template: TemplateKind,
    pitch: i8,
) -> (f64, f64) {
    let a_key = shifted(p.a.key(), p.a_pitch);
    let b_key = shifted(p.b.key(), pitch);
    let key = cfg.selection.key_weight
        * key_cost(a_key, b_key, &cfg.key)
        * cfg.templates.get(template).tonal_overlap;
    let penalty = if pitch != 0 {
        cfg.key.pitch_shift_penalty
    } else {
        0.0
    };
    (key, penalty)
}

/// Parts for a choice whose cost is `base + cue + body + level + extra` then `+ harmony`.
fn parts(
    technique: f64,
    moment: f64,
    overlap: f64,
    level: f64,
    (key, pitch): (f64, f64),
) -> CostParts {
    CostParts {
        technique: technique + pitch,
        key,
        moment,
        overlap,
        level,
        ..CostParts::default()
    }
}

/// The most a synced technique may stretch either song (TX-01): the scorecard's S12 limit
/// while a vocal may be audible, the ramp limit only where both songs are known not to sing
/// at the exit and the entry.
fn stretch_limit(p: &PairInput<'_>, cfg: &PlannerConfig, exit_s: f64, entry_s: f64) -> f64 {
    let silent = |v: Option<f32>| v.is_some_and(|v| v < cfg.selection.vocal_activity_threshold);
    if silent(p.a.vocal_at(exit_s)) && silent(p.b.vocal_at(entry_s)) {
        cfg.tempo.sync_with_ramp_max
    } else {
        cfg.tempo.stretch_max_with_vocal
    }
}

#[allow(clippy::too_many_arguments)]
fn synced(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    entries: &[Point],
    ratio: f64,
    gap: f64,
    out: &mut Best,
) {
    let tr = &cfg.transitions;
    let class = crate::tempo::class(gap, &cfg.tempo);
    let mut lengths: Vec<(TemplateKind, u32)> = Vec::new();
    match (class, p.express) {
        (SyncClass::Free, false) => {
            lengths.extend(
                tr.blend_lengths_beats
                    .iter()
                    .map(|&l| (TemplateKind::BlendBassSwap, l)),
            );
            lengths.push((TemplateKind::QuickBlend, tr.quick_blend_max_beats));
            lengths.push((TemplateKind::QuickBlend, tr.quick_blend_min_beats));
        }
        (SyncClass::Free, true) => {
            lengths.push((TemplateKind::BlendBassSwap, tr.express_blend_beats));
            lengths.push((TemplateKind::QuickBlend, tr.quick_blend_min_beats));
        }
        (SyncClass::Ramp, false) => {
            lengths.extend(
                tr.blend_lengths_beats
                    .iter()
                    .filter(|&&l| l <= 32)
                    .map(|&l| (TemplateKind::TempoRampBlend, l)),
            );
        }
        _ => {}
    }
    // Each length with the bass handovers it allows (ADR 0033): a quick blend swaps at its
    // middle; a blend of 32 beats or more may swap early, in the middle or late.
    let mut options: Vec<(TemplateKind, u32, TechniqueParams)> = Vec::new();
    for &(template, length) in &lengths {
        if template == TemplateKind::QuickBlend {
            options.push((template, length, TechniqueParams::default()));
        } else if length >= 32 && !p.express {
            for &swap in &tr.bass_swap_points {
                let params = TechniqueParams {
                    bass_swap: Some(swap),
                    ..TechniqueParams::default()
                };
                options.push((template, length, params));
            }
        } else {
            let params = TechniqueParams {
                bass_swap: Some(SwapPoint::Middle),
                ..TechniqueParams::default()
            };
            options.push((template, length, params));
        }
    }
    let max_pitch = i8::try_from(cfg.key.max_pitch_shift_semitones).unwrap_or(0);
    for exit in exits {
        let Some(exit_bar) = exit.bar.filter(|&b| p.a.is_phrase_start(b)) else {
            continue;
        };
        let Some(a0) = p.a.downbeat_index(exit_bar) else {
            continue;
        };
        for entry in entries {
            let Some(entry_bar) = entry.bar.filter(|&b| p.b.is_phrase_start(b)) else {
                continue;
            };
            let Some(b0) = p.b.downbeat_index(entry_bar) else {
                continue;
            };
            for &(template, length, params) in &options {
                let Some(clock) = SyncClock::new(
                    p.a,
                    a0,
                    p.b,
                    b0,
                    ratio,
                    length,
                    cfg.tempo.ramp_max_change_per_bar,
                ) else {
                    continue;
                };
                if clock.max_deviation > stretch_limit(p, cfg, exit.time, entry.time) {
                    continue;
                }
                let (Some(a_start), Some(a_end), Some(b_free)) = (
                    clock.a_ramp_start(p.a),
                    p.a.beat_time(a0 as f64 + f64::from(length)),
                    clock.b_native_from(p.b),
                ) else {
                    continue;
                };
                // With a window (skip), the whole transition, ramp included, must lie in it:
                // earlier is already committed.
                if a_start < p.a_free_from_s - EPS_S
                    || p.window.is_some_and(|(lo, _)| a_start < lo - EPS_S)
                    || a_end > p.a.audible().1 + EPS_S
                    || b_free > p.b.audible().1
                {
                    continue;
                }
                if let Some((lo, hi)) = p.window
                    && (exit.time < lo - EPS_S || exit.time > hi + EPS_S)
                {
                    continue;
                }
                let t_base = cfg.templates.get(template).base;
                let moment = cue_cost(cfg, exit, entry);
                let overlap = body_cost(cfg, p, exit, entry);
                let level = level_cost(cfg, p, a_start.min(exit.time), b_free);
                let length_pref = if template == TemplateKind::QuickBlend {
                    0.0
                } else {
                    LENGTH_PREFERENCE_COST
                        * (f64::from(length) / PREFERRED_BLEND_BEATS).log2().abs()
                };
                let base = t_base + moment + overlap + level + length_pref;
                for pitch in pitch_options(p, max_pitch) {
                    let cost = base + harmony(cfg, p, template, pitch);
                    let parts = parts(
                        t_base + length_pref,
                        moment,
                        overlap,
                        level,
                        harmony_parts(cfg, p, template, pitch),
                    );
                    let period = p.a.beat_period().unwrap_or(0.5);
                    offer(
                        out,
                        cfg,
                        p,
                        Choice {
                            risky: false,
                            spec: TransitionSpec {
                                template,
                                express: p.express,
                                outgoing: p.a.id(),
                                incoming: p.b.id(),
                                outgoing_bar: Some(exit_bar),
                                outgoing_s: exit.time,
                                incoming_bar: Some(entry_bar),
                                incoming_s: entry.time,
                                length_beats: length,
                                length_s: f64::from(length) * period,
                                tempo: TempoPlan::Synced {
                                    beats_ratio: ratio,
                                    ramp_before_beats: clock.before,
                                    ramp_after_beats: clock.after,
                                },
                                pitch_shift_semitones: pitch,
                                params,
                            },
                            cost,
                            parts,
                            b_free_from_s: b_free,
                            tempo_gap: None,
                        },
                    );
                }
            }
        }
    }
}

/// Pitch shifts worth trying for B: none, and ±1.. semitones when the keys clash.
fn pitch_options(p: &PairInput<'_>, max_pitch: i8) -> Vec<i8> {
    let mut out = vec![0];
    let a_key = shifted(p.a.key(), p.a_pitch);
    let clash = matches!((a_key, p.b.key()), (Some((ka, _)), Some((kb, _)))
        if ka.relation(kb) == dj_core::music::KeyRelation::Clash);
    if clash {
        for s in 1..=max_pitch {
            out.push(-s);
            out.push(s);
        }
    }
    out
}

fn meter_trusted(t: &Prepared, cfg: &PlannerConfig) -> bool {
    t.grid()
        .is_some_and(|g| g.meter_confidence >= cfg.confidence.min_meter_confidence_for_sync)
}

fn unsynced(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    entries: &[Point],
    out: &mut Best,
) {
    let tr = &cfg.transitions;
    let Some(period) = p.a.beat_period() else {
        return;
    };
    let a_end = p.a.audible().1;
    // Unsynced templates follow A's own warp, so during skip they may start while A still
    // ramps; otherwise only once A's entry is over.
    let free = p.window.map_or(p.a_free_from_s, |(lo, _)| lo);
    for exit in exits {
        let Some(exit_bar) = exit.bar else {
            continue;
        };
        for entry in entries {
            let common =
                |template: TemplateKind, length_beats: u32, length_s: f64| TransitionSpec {
                    template,
                    express: p.express,
                    outgoing: p.a.id(),
                    incoming: p.b.id(),
                    outgoing_bar: Some(exit_bar),
                    outgoing_s: exit.time,
                    incoming_bar: entry.bar,
                    incoming_s: entry.time,
                    length_beats,
                    length_s,
                    tempo: TempoPlan::Native,
                    pitch_shift_semitones: 0,
                    params: TechniqueParams::default(),
                };
            // Echo-out: A's echo builds before the pivot; B lands on its one there. Each delay
            // and tail of the grid (ADR 0033); the express one keeps the shortest of each.
            let build = if p.express {
                tr.express_echo_build_beats
            } else {
                tr.echo_build_beats
            };
            if exit.time - f64::from(build) * period >= free - EPS_S {
                let t = TemplateKind::EchoOut;
                let (base, moment) = (cfg.templates.get(t).base, cue_cost(cfg, exit, entry));
                let level = level_cost(cfg, p, exit.time - f64::from(build) * period, entry.time);
                for echo in echo_options(cfg, p.a, p.express) {
                    let mut spec = common(t, build, f64::from(build) * period);
                    spec.params.echo = echo;
                    offer(
                        out,
                        cfg,
                        p,
                        Choice {
                            risky: false,
                            spec,
                            cost: base + moment + level + harmony(cfg, p, t, 0),
                            parts: parts(base, moment, 0.0, level, harmony_parts(cfg, p, t, 0)),
                            b_free_from_s: entry.time,
                            tempo_gap: None,
                        },
                    );
                }
            }
            // Cut on the one: both downbeats must be trusted.
            let xf = if p.express {
                tr.cut_crossfade_min_ms
            } else {
                tr.cut_crossfade_max_ms
            } / 1e3;
            // Never for skip: it must not hard-cut. With or without a gap of silence before B
            // lands (ADR 0033).
            for &gap in &tr.cut_gap_beats {
                let gap_s = f64::from(gap) * period;
                if p.express
                    || entry.bar.is_none()
                    || !meter_trusted(p.a, cfg)
                    || !meter_trusted(p.b, cfg)
                    || exit.time - gap_s - xf < free - EPS_S
                {
                    continue;
                }
                let t = TemplateKind::CutOnOne;
                let (base, moment) = (cfg.templates.get(t).base, cue_cost(cfg, exit, entry));
                let level = level_cost(cfg, p, exit.time - gap_s, entry.time);
                let mut spec = common(t, 0, xf);
                spec.params.cut_gap_beats = gap;
                offer(
                    out,
                    cfg,
                    p,
                    Choice {
                        risky: false,
                        spec,
                        cost: base + moment + level + harmony(cfg, p, t, 0),
                        parts: parts(base, moment, 0.0, level, harmony_parts(cfg, p, t, 0)),
                        b_free_from_s: entry.time,
                        tempo_gap: None,
                    },
                );
            }
            // Filter fade across a beatless stretch of B (B's beat arrives as A leaves) or of
            // A (from the pivot), so mismatched beats never play together.
            let max = if p.express {
                tr.filter_fade_min_beats
            } else {
                tr.filter_fade_max_beats
            };
            let cap = (f64::from(max) * period).min(a_end - exit.time);
            let fade = if let Some(b_end) = p.b.beatless_until(entry.time) {
                // B starts in its beatless stretch on one of its phrase starts (S10): the
                // latest one that leaves room for the shortest fade. The fade lasts at most
                // `cap`; where A has filtered away, B's intro carries the mix alone until its
                // beat, so it must be loud enough to.
                let min_s = f64::from(tr.filter_fade_min_beats) * period;
                let b_in =
                    p.b.phrase_starts
                        .iter()
                        .rev()
                        .filter_map(|&bar| p.b.bar_time(bar))
                        .find(|&t| t >= entry.time - EPS_S && t + min_s <= b_end + EPS_S);
                let floor = p.a.level_db(exit.time - 1.5).min(p.b.level_db(b_end + 3.0))
                    - tr.filter_fade_max_dip_lu;
                b_in.filter(|_| p.b.level_db(b_end - 1.5) >= floor)
                    .map(|b_in| (b_in, (b_end - b_in).min(cap)))
            } else {
                p.a.beatless_until(exit.time)
                    .map(|a_beatless_end| (entry.time, (a_beatless_end - exit.time).min(cap)))
            };
            if let Some((b_in, length_s)) = fade {
                let length = (length_s / period).round() as u32;
                if length >= tr.filter_fade_min_beats && b_in + length_s <= p.b.audible().1 {
                    let t = TemplateKind::FilterFade;
                    let base = cfg.templates.get(t).base;
                    let moment = cue_cost(cfg, exit, entry);
                    let overlap = body_cost(cfg, p, exit, entry);
                    let level = level_cost(cfg, p, exit.time, b_in + length_s);
                    for filter in filter_options(cfg, p.express) {
                        let mut spec = common(t, length, length_s);
                        if b_in > entry.time + EPS_S {
                            spec.incoming_s = b_in;
                            spec.incoming_bar = None;
                        }
                        spec.params.filter = filter;
                        offer(
                            out,
                            cfg,
                            p,
                            Choice {
                                risky: false,
                                spec,
                                cost: base + moment + overlap + level + harmony(cfg, p, t, 0),
                                parts: parts(
                                    base,
                                    moment,
                                    overlap,
                                    level,
                                    harmony_parts(cfg, p, t, 0),
                                ),
                                b_free_from_s: b_in + length_s,
                                tempo_gap: None,
                            },
                        );
                    }
                }
            }
        }
    }
}

/// Plain crossfades at A's exit points.
fn plain(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    exits: &[Point],
    entries: &[Point],
    out: &mut Best,
) {
    let len = crossfade_s(p, cfg);
    let a_end = p.a.audible().1;
    let t = TemplateKind::PlainCrossfade;
    for exit in exits {
        if exit.time + len > a_end {
            continue;
        }
        for entry in entries {
            let base = cfg.templates.get(t).base;
            let moment = cue_cost(cfg, exit, entry);
            let overlap = body_cost(cfg, p, exit, entry);
            let level = level_cost(cfg, p, exit.time, entry.time + len);
            offer(
                out,
                cfg,
                p,
                Choice {
                    risky: false,
                    spec: plain_spec(p, exit.bar, exit.time, entry, len),
                    cost: base + moment + overlap + level + harmony(cfg, p, t, 0),
                    parts: parts(base, moment, overlap, level, harmony_parts(cfg, p, t, 0)),
                    b_free_from_s: entry.time + len,
                    tempo_gap: None,
                },
            );
        }
    }
}

fn crossfade_s(p: &PairInput<'_>, cfg: &PlannerConfig) -> f64 {
    if p.express {
        cfg.transitions.express_crossfade_s
    } else {
        cfg.transitions.plain_crossfade_s
    }
}

fn plain_spec(
    p: &PairInput<'_>,
    bar: Option<i32>,
    at: f64,
    entry: &Point,
    len: f64,
) -> TransitionSpec {
    TransitionSpec {
        template: TemplateKind::PlainCrossfade,
        express: p.express,
        outgoing: p.a.id(),
        incoming: p.b.id(),
        outgoing_bar: bar,
        outgoing_s: at,
        incoming_bar: entry.bar,
        incoming_s: entry.time,
        length_beats: p
            .a
            .beat_period()
            .map_or(0, |period| (len / period).round() as u32),
        length_s: len,
        tempo: TempoPlan::Native,
        pitch_shift_semitones: 0,
        params: TechniqueParams::default(),
    }
}

/// The echoes an echo-out may use (ADR 0033): every delay and tail of the grid, each with the
/// feedback that brings its repeats down by `echo_tail_decay_db` over the tail. The express one
/// keeps the fixed echo of `echo_delay_beats`, `echo_feedback` and `echo_tail_s` (`None`).
pub(crate) fn echo_options(
    cfg: &PlannerConfig,
    a: &Prepared,
    express: bool,
) -> Vec<Option<EchoParams>> {
    if express {
        return vec![None];
    }
    let tr = &cfg.transitions;
    let bpb = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
    let mut out = Vec::with_capacity(tr.echo_delays_beats.len() * tr.echo_tail_bars.len());
    for &delay_beats in &tr.echo_delays_beats {
        for &tail_bars in &tr.echo_tail_bars {
            out.push(Some(EchoParams {
                delay_beats,
                feedback: echo_feedback(tr.echo_tail_decay_db, delay_beats, tail_bars, bpb),
                tail_bars,
            }));
        }
    }
    out
}

/// Feedback that brings an echo's repeats down by `decay_db` over `tail_bars` bars of
/// `beats_per_bar` beats with a delay of `delay_beats`, at most 0.9.
pub(crate) fn echo_feedback(
    decay_db: f64,
    delay_beats: f64,
    tail_bars: u32,
    beats_per_bar: f64,
) -> f32 {
    let repeats = (f64::from(tail_bars) * beats_per_bar / delay_beats.max(1e-3)).max(1.0);
    (10f64.powf(-decay_db / 20.0 / repeats)).min(0.9) as f32
}

/// The filters a filter fade may use (ADR 0033): every sweep and resonance of the grid. The
/// express one keeps the fixed rule (`None`): A's low-pass into a beatless intro, both songs
/// swept otherwise.
fn filter_options(cfg: &PlannerConfig, express: bool) -> Vec<Option<FilterParams>> {
    if express {
        return vec![None];
    }
    let tr = &cfg.transitions;
    let mut out = Vec::new();
    for &swept in &tr.filter_sweeps {
        for &resonance in &tr.filter_resonances {
            out.push(Some(FilterParams { swept, resonance }));
        }
    }
    out
}

/// The fail-safe: an equal-power crossfade ending with A's audio (or as soon as A is free, if
/// A is shorter than that), into B's best entry.
fn fallback(p: &PairInput<'_>, cfg: &PlannerConfig, entries: &[Point]) -> Choice {
    let mut len = crossfade_s(p, cfg);
    let (start, end) = p.a.audible();
    let free = p.window.map_or(p.a_free_from_s, |(lo, _)| lo);
    let mut at = (end - len).max(free).max(start);
    if let Some((lo, hi)) = p.window {
        at = at.clamp(lo, hi.max(lo));
    }
    if at + len > end {
        len = (end - at).max(cfg.transitions.express_crossfade_s.min(len));
    }
    let entry = entries.first().copied().unwrap_or(Point {
        bar: None,
        time: p.b.audible().0,
        score: 0.0,
    });
    let t = TemplateKind::PlainCrossfade;
    let base = cfg.templates.get(t).base;
    Choice {
        risky: false,
        spec: plain_spec(p, None, at, &entry, len),
        cost: base + cfg.selection.cue_weight + harmony(cfg, p, t, 0),
        parts: parts(
            base,
            cfg.selection.cue_weight,
            0.0,
            0.0,
            harmony_parts(cfg, p, t, 0),
        ),
        b_free_from_s: entry.time + len,
        tempo_gap: None,
    }
}

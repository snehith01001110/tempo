//! Transition templates: which techniques a pair allows, with what parameters, at what cost.
//!
//! Every template is tried at the best few exit points of A and entry points of B: from the mix
//! map when analysis made one (phrase starts, never in a fade-out, ranked by level and
//! position), else from the cues. Each option pays for leaving A, or landing on B, below body
//! level (`level_cost`). The cheapest
//! feasible option wins; `PlainCrossfade` is always feasible, so a pair always has a plan.

use dj_core::analysis::{
    CueKind, Ending, EventKind, IntroKind, MixCapability, MixPoint, SectionKind,
};
use dj_core::config::PlannerConfig;
use dj_core::transition::{
    AcapellaDirection, EchoParams, FilterParams, SwapPoint, TechniqueParams, TemplateKind,
    TempoPlan, TransitionSpec,
};

use crate::clock::SyncClock;
use crate::harmony::{key_cost, shifted};
use crate::predict::predict;
use crate::tempo::{SyncClass, match_tempo};
use crate::track::Prepared;

mod moments;
mod tease;
pub(crate) use tease::{LoopSpan, TeaseSpan};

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
    /// The mashup map's entries for this pair (TX-07): A's vocal over B's music as A leaves,
    /// and B's vocal over A's music as B arrives.
    pub(crate) mashups: &'a [dj_core::mashup::MashupFit],
    /// A deck is free for a tease (TX-08): the engine has four or more.
    pub(crate) teases: bool,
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
    /// What a link took off the step (TX-11, ADR 0036): zero or negative, at most
    /// `planner.links.max_bonus` off, only for a transition predicted clean.
    #[serde(default)]
    pub link: f64,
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
            + self.link
    }
}

#[derive(Clone, Copy, Debug)]
struct Point {
    bar: Option<i32>,
    time: f64,
    score: f64,
    /// Four bars into an eight-bar phrase (AN-01): only short families use it (TX-05).
    half: bool,
    /// An entry where the hook or a drop starts: a family that declares a moment scores it in
    /// full (TX-05).
    strong: bool,
    /// An entry beyond `entry_until_fraction`: only a family that declares a moment uses it.
    late: bool,
    /// What the mix map says around the point, when TX-05's rules apply to its song.
    facts: Option<Facts>,
}

impl Point {
    /// A phrase start or a cue, as before TX-05.
    const fn plain(bar: Option<i32>, time: f64, score: f64) -> Self {
        Self {
            bar,
            time,
            score,
            half: false,
            strong: false,
            late: false,
            facts: None,
        }
    }

    /// Whether `template` may use the point (TX-05): half phrases for short families, late
    /// entries for families that declare a moment.
    fn fits(&self, template: TemplateKind) -> bool {
        (!self.half || template.is_short()) && (!self.late || template.declarations().moment)
    }
}

/// What the mix map says around a point (AN-01), read in the misfit term (TX-05).
#[derive(Clone, Copy, Debug)]
struct Facts {
    drums_before: bool,
    drums_after: bool,
    pitched_after: bool,
    /// The song's very start, and it opens with a voice.
    opens_with_voice: bool,
}

impl Facts {
    fn of(m: &MixPoint, opens_with_voice: bool) -> Self {
        Self {
            drums_before: m.drums_before,
            drums_after: m.drums_after,
            pitched_after: m.pitched_after,
            opens_with_voice,
        }
    }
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
    // Families the style leaves out (TX-10): `planner.templates.<family>.min_style`.
    out.refused = TemplateKind::ALL
        .into_iter()
        .filter(|&t| {
            t != TemplateKind::PlainCrossfade
                && cfg.templates.get(t).min_style > cfg.variety.style + 1e-9
        })
        .collect();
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
            mashup(p, cfg, tm.beats_ratio, &mut out);
            tease::tease_recall(p, cfg, &exits, tm.beats_ratio, tm.gap, &mut out);
            tease::loop_in(p, cfg, &exits, tm.beats_ratio, tm.gap, &mut out);
            moments::double_drop(p, cfg, tm.beats_ratio, tm.gap, &mut out);
        }
        unsynced(p, cfg, &exits, &entries, &mut out);
        moments::unsynced_moments(p, cfg, &exits, &entries, &mut out);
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
    /// Families the style does not offer (TX-10): their options are dropped.
    refused: Vec<TemplateKind>,
}

impl Best {
    fn offer(&mut self, choice: Choice) {
        if self.refused.contains(&choice.spec.template) {
            return;
        }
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
            .map(|(bar, time)| Point::plain(Some(bar), time, PLAIN_PHRASE_SCORE))
            .collect();
        if pts.is_empty() {
            pts.extend(
                downbeats_in(a, lo, hi)
                    .into_iter()
                    .take(n)
                    .map(|(bar, time)| Point::plain(Some(bar), time, 0.0)),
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
        .map(|c| Point::plain(Some(c.bar), c.time_s, f64::from(c.score)))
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
            .map(|(bar, time)| Point::plain(Some(bar), time, PLAIN_PHRASE_SCORE))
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
    let fallback = Point::plain(None, start, PLAIN_PHRASE_SCORE);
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
        .map(|c| Point::plain(Some(c.bar), c.time_s, f64::from(c.score)))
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
            .map(|(bar, time)| Point::plain(Some(bar), time, PLAIN_PHRASE_SCORE))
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
    let vocals = cfg.points.enabled;
    // A mashup passage (TX-10): the map's notes, not the key labels, say whether it fits (the
    // audition still hears S9), and its predicted hole runs high (TX-07: 2.6 LU predicted
    // against 0.3 and 1.3 measured on the fixtures), so it has `mashup.hole_allowance_lu`.
    let passage = spec.template == TemplateKind::MashupPassage;
    let keys_clash = keys_clash && !passage;
    let hole_gate = sel.hole_gate_lu
        + if passage {
            cfg.mashup.hole_allowance_lu
        } else {
            0.0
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
            + usize::from(pr.hole_lu > hole_gate - margin)
            + usize::from(pr.jump_db > jump_gate - margin)
            // S6 and S11 where the vocal lines are known (TX-05).
            + usize::from(
                vocals
                    && pr
                        .vocal_clash_bars
                        .is_some_and(|v| v > sel.vocal_clash_max_bars * share),
            )
            + usize::from(vocals && pr.vocal_cut == Some(true))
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

/// Exit candidates from A's mix map: phrase starts in the later part of A (after `lo`), never
/// inside a fade-out, best first by level before them and lateness. Where TX-05's rules apply
/// to A, the later part starts once A has played `points.min_play_s` alone and its hook
/// `points.hooks_heard` times (`exit_from_fraction` without a hook); half phrases are tried
/// too (for short families), and a point's score takes in its events ([`exit_event`]).
/// Otherwise the later part starts at `exit_from_fraction` of A's span, as before TX-05.
fn map_exits(p: &PairInput<'_>, cfg: &PlannerConfig, lo: f64, hi: f64) -> Option<Vec<Point>> {
    let a = p.a;
    let map = a.mix_map()?;
    let (start, end) = a.audible();
    let fraction_from = (start + cfg.selection.exit_from_fraction * (end - start)).max(lo);
    if !a.dj_points(&cfg.points) {
        let pts = exit_points(p, cfg, map, fraction_from, hi, false);
        return (!pts.is_empty()).then_some(pts);
    }
    let from = exit_from(p, cfg).max(lo);
    let mut pts = exit_points(p, cfg, map, from, hi, true);
    if pts.is_empty() && from > fraction_from + EPS_S {
        // The hooks end too late to leave after them: as a song without a hook.
        pts = exit_points(p, cfg, map, fraction_from, hi, true);
    }
    (!pts.is_empty()).then_some(pts)
}

/// Where A may first be left, by TX-05's rules: once it has played `min_play_s` alone and,
/// with a hook, once the hook has played `hooks_heard` times after its entry (counting one it
/// entered inside); without a hook, from `exit_from_fraction` of its span.
fn exit_from(p: &PairInput<'_>, cfg: &PlannerConfig) -> f64 {
    let a = p.a;
    let pt = &cfg.points;
    let (start, end) = a.audible();
    let alone = p.a_free_from_s.max(start);
    // A song too short for `min_play_s` still plays half of what is left alone (TX-10, from
    // TX-12: a short song entered late otherwise had no bar to itself).
    let mut from = alone + pt.min_play_s.min(0.5 * (end - alone).max(0.0));
    let hooks = a.hook_occurrences();
    if hooks.is_empty() {
        return from.max(start + cfg.selection.exit_from_fraction * (end - start));
    }
    let heard: Vec<f64> = hooks
        .iter()
        .filter(|h| h.end_s > alone + EPS_S)
        .map(|h| h.end_s)
        .collect();
    let n = (pt.hooks_heard as usize).min(heard.len());
    if n > 0 {
        from = from.max(heard[n - 1]);
    }
    from
}

/// A's exit points from `from` to `hi` (leaving a bar of A after each): the best
/// `mix_point_candidates` phrase starts, and with `rules` the best half as many half phrases.
fn exit_points(
    p: &PairInput<'_>,
    cfg: &PlannerConfig,
    map: &dj_core::analysis::MixMap,
    from: f64,
    hi: f64,
    rules: bool,
) -> Vec<Point> {
    let a = p.a;
    let (start, end) = a.audible();
    let alone = p.a_free_from_s.max(start);
    let bar_s = a.beat_period().unwrap_or(0.5) * 4.0;
    let share = if rules { cfg.points.event_share } else { 0.0 };
    let point = |m: &MixPoint, half: bool| {
        let lateness = ((m.time_s - from) / (end - from).max(1e-6)).clamp(0.0, 1.0);
        let level = 1.0
            - (f64::from(-m.before_lu) - cfg.selection.level_tolerance_lu).clamp(0.0, 10.0) / 10.0;
        // Its position: near the share of the song the style plays (TX-10), later when
        // equally near.
        let played = (m.time_s - alone) / (end - start).max(1e-6);
        let off = (played - cfg.selection.play_share).abs() / cfg.selection.play_share_tolerance;
        let position = 0.9 / (1.0 + off * off) + 0.1 * lateness;
        let base = 0.5 * position + 0.5 * level;
        let event = if rules {
            exit_event(a, cfg, m.time_s)
        } else {
            0.0
        };
        Point {
            half,
            facts: rules.then(|| Facts::of(m, false)),
            ..Point::plain(Some(m.bar), m.time_s, (1.0 - share) * base + share * event)
        }
    };
    let usable =
        |m: &&MixPoint| !m.in_fade_out && m.time_s >= from - EPS_S && m.time_s + bar_s <= hi;
    let n = cfg.transitions.mix_point_candidates as usize;
    let mut full: Vec<Point> = map
        .points
        .iter()
        .filter(usable)
        .filter(|m| a.is_phrase_start(m.bar))
        .map(|m| point(m, false))
        .collect();
    best_first(&mut full, n);
    if rules {
        let mut half: Vec<Point> = map
            .points
            .iter()
            .filter(usable)
            .filter(|m| m.half_phrase && !a.is_phrase_start(m.bar))
            .map(|m| point(m, true))
            .collect();
        best_first(&mut half, n.div_ceil(2));
        full.extend(half);
    }
    full
}

/// Sorts points best first (ties: earlier first) and keeps `n`.
fn best_first(pts: &mut Vec<Point>, n: usize) {
    pts.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.time.total_cmp(&y.time)));
    pts.truncate(n);
}

/// How good A's time `t` is to leave from, 0..1 (TX-05): the best of the events there. A point
/// a vocal line sings into scores nothing: only an echo-out may leave there.
fn exit_event(a: &Prepared, cfg: &PlannerConfig, t: f64) -> f64 {
    let pt = &cfg.points;
    let period = a.beat_period().unwrap_or(0.5);
    let bar = period * f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
    let phrase = bar * f64::from(cfg.transitions.phrase_bars);
    if a.singing(t - period / 2.0) == Some(true) {
        return 0.0;
    }
    let mut best = 0.0f64;
    for h in a.hook_occurrences() {
        let d = t - h.end_s;
        if d.abs() <= bar / 2.0 {
            best = best.max(pt.after_hook);
        } else if d > 0.0 && d <= phrase + bar / 2.0 {
            best = best.max(pt.after_hook / 2.0);
        }
    }
    if let Some(lines) = a.vocal_lines()
        && lines
            .iter()
            .any(|&(_, e)| e <= t + EPS_S && t - e <= pt.line_ended_beats * period + EPS_S)
    {
        best = best.max(pt.line_ended);
    }
    for e in a.events() {
        match e.kind {
            EventKind::Breakdown if (e.start_s - t).abs() <= bar / 2.0 => {
                best = best.max(pt.before_breakdown);
            }
            EventKind::Drop => {
                let section_end = a.section_at(e.start_s).map(|s| s.end_s);
                if (t - e.start_s - phrase).abs() <= bar / 2.0
                    || section_end.is_some_and(|s| (s - t).abs() <= bar / 2.0)
                {
                    best = best.max(pt.drop_phrase_end);
                }
            }
            _ => {}
        }
    }
    best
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
            Point::plain(
                Some(m.bar),
                m.time_s,
                SKIP_SOONER_SHARE * earliness + (1.0 - SKIP_SOONER_SHARE) * level,
            )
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
/// Where TX-05's rules apply to B, half phrases are tried too (for short families), a point's
/// score takes in its events ([`entry_event`]), and the hook's starts and drops beyond
/// `entry_until_fraction` are tried as late entries (for families that declare a moment) where
/// at least `points.late_entry_min_remaining_s` of B is left.
fn map_entries(b: &Prepared, cfg: &PlannerConfig) -> Option<Vec<Point>> {
    let map = b.mix_map()?;
    let (start, end) = b.audible();
    let until = start + cfg.selection.entry_until_fraction * (end - start);
    let rules = b.dj_points(&cfg.points);
    let share = if rules { cfg.points.event_share } else { 0.0 };
    let first = map
        .points
        .iter()
        .find(|m| m.time_s >= start - EPS_S)
        .map(|m| m.bar);
    let point = |m: &MixPoint, half: bool, late: bool| {
        let earliness = 1.0 - ((m.time_s - start) / (until - start).max(1e-6)).clamp(0.0, 1.0);
        let level = 1.0
            - (f64::from(-m.after_lu) - cfg.selection.level_tolerance_lu).clamp(0.0, 10.0) / 10.0;
        let base = 0.5 * earliness + 0.5 * level;
        let event = if rules {
            entry_event(b, cfg, m, map.intro)
        } else {
            0.0
        };
        let opens_with_voice = map.intro == IntroKind::VocalFirst && Some(m.bar) == first;
        Point {
            half,
            late,
            strong: rules && strong_at(b, m.time_s),
            facts: rules.then(|| Facts::of(m, opens_with_voice)),
            ..Point::plain(Some(m.bar), m.time_s, (1.0 - share) * base + share * event)
        }
    };
    let n = cfg.transitions.mix_point_candidates as usize;
    let early = |m: &&MixPoint| !m.in_fade_out && m.time_s >= start - EPS_S && m.time_s <= until;
    let mut pts: Vec<Point> = map
        .points
        .iter()
        .filter(early)
        .filter(|m| b.is_phrase_start(m.bar))
        .map(|m| point(m, false, false))
        .collect();
    best_first(&mut pts, n);
    if rules {
        let mut half: Vec<Point> = map
            .points
            .iter()
            .filter(early)
            .filter(|m| m.half_phrase && !b.is_phrase_start(m.bar))
            .map(|m| point(m, true, false))
            .collect();
        best_first(&mut half, n.div_ceil(2));
        pts.extend(half);
        let mut late: Vec<Point> = map
            .points
            .iter()
            .filter(|m| {
                !m.in_fade_out
                    && m.time_s > until
                    && end - m.time_s >= cfg.points.late_entry_min_remaining_s
                    && (b.is_phrase_start(m.bar) || m.half_phrase)
                    && strong_at(b, m.time_s)
            })
            .map(|m| point(m, !b.is_phrase_start(m.bar), true))
            .collect();
        // Best first by the level after them.
        late.sort_by(|x, y| {
            let after = |p: &Point| b.level_lu(p.time, p.time + 8.0).unwrap_or(-99.0);
            after(y)
                .total_cmp(&after(x))
                .then(x.time.total_cmp(&y.time))
        });
        late.truncate(cfg.points.late_entries as usize);
        pts.extend(late);
    }
    (!pts.is_empty()).then_some(pts)
}

/// Whether the hook or a drop starts at B's time `t` (within half a beat).
fn strong_at(b: &Prepared, t: f64) -> bool {
    let tol = b.beat_period().unwrap_or(0.5) / 2.0;
    b.hook_occurrences()
        .iter()
        .any(|h| (h.start_s - t).abs() <= tol)
        || b.events()
            .iter()
            .any(|e| e.kind == EventKind::Drop && (e.start_s - t).abs() <= tol)
}

/// How good B's point `m` is to enter on, 0..1 (TX-05): an intro with a beat, or the top of a
/// verse. (The hook and a drop are scored by the family: see [`cue_cost`].)
fn entry_event(b: &Prepared, cfg: &PlannerConfig, m: &MixPoint, intro: IntroKind) -> f64 {
    let pt = &cfg.points;
    let label = b.section_at(m.time_s).and_then(|s| s.label).map(|l| l.kind);
    let in_intro = match label {
        Some(k) => k == SectionKind::Intro,
        None => b.section_at(m.time_s).is_some_and(|s| {
            s.role == dj_core::analysis::SectionRole::Intro
                && matches!(intro, IntroKind::DrumsOnly | IntroKind::FullBand)
        }),
    };
    let mut best = 0.0f64;
    if in_intro && m.drums_after {
        best = best.max(pt.intro_with_beat);
    }
    if m.section_start && label == Some(SectionKind::Verse) {
        best = best.max(pt.verse_top);
    }
    best
}

/// The cue part of a transition's cost: how good its exit and entry are. A family that
/// declares a moment scores an entry on the hook or a drop in full (TX-05).
fn cue_cost(cfg: &PlannerConfig, template: TemplateKind, exit: &Point, entry: &Point) -> f64 {
    let entry_score = if entry.strong && template.declarations().moment {
        1.0
    } else {
        entry.score
    };
    cfg.selection.cue_weight * (1.0 - (exit.score + entry_score) / 2.0).clamp(0.0, 1.0)
}

/// The misfit part of a transition's cost (TX-05): what the mix map says around its exit and
/// entry against what the family wants (`planner.points`). Zero where TX-05's rules do not
/// apply to a song. `a_until` is A's time when the overlap ends, for families that hold A
/// under B.
fn misfit(
    cfg: &PlannerConfig,
    p: &PairInput<'_>,
    template: TemplateKind,
    exit: &Point,
    entry: &Point,
    a_until: Option<f64>,
) -> f64 {
    let pt = &cfg.points;
    let blend = template.is_synced();
    let lands = blend || template == TemplateKind::EchoOut || template.declarations().moment;
    let mut cost = 0.0;
    if let Some(f) = entry.facts {
        if lands && !f.drums_after {
            cost += pt.entry_without_drums;
        }
        if blend && f.pitched_after {
            let sure = match (p.a.key(), p.b.key()) {
                (Some((_, x)), Some((_, y))) => f64::from(x.min(y)).clamp(0.0, 1.0),
                _ => 0.0,
            };
            cost += pt.pitched_entry_unsure_key
                * (1.0 - sure)
                * cfg.templates.get(template).tonal_overlap;
        }
        if blend && f.opens_with_voice {
            cost += pt.vocal_first_blend;
        }
    }
    if let Some(f) = exit.facts
        && blend
        && !f.drums_before
    {
        cost += pt.exit_without_drums;
    }
    if let Some(until) = a_until
        && exit.facts.is_some()
        && let Some(map) = p.a.mix_map()
        && let Ending::FadeOut { start_s } | Ending::QuietOutro { start_s } = map.ending
        && until > start_s + EPS_S
    {
        cost += pt.overlap_into_ending;
    }
    cost
}

/// The vocal-clash cost of an overlap: none when both tracks have stems (blends hand vocals
/// over) or when both songs' vocal lines are known (the predicted S6 judges it, TX-05), the
/// vocal-overlap penalty when both sing by their vocal activity, else the body-overlap proxy.
fn body_cost(cfg: &PlannerConfig, p: &PairInput<'_>, exit: &Point, entry: &Point) -> f64 {
    let sel = &cfg.selection;
    if p.a.has_stems() && p.b.has_stems() {
        return 0.0;
    }
    if cfg.points.enabled && p.a.vocal_lines().is_some() && p.b.vocal_lines().is_some() {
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
    // The techniques that use the stems or the vocal lines (TX-06), 16 and 32 beats each.
    let stems = p.a.has_stems() && p.b.has_stems();
    let folded = (ratio - 1.0).abs() > 1e-6;
    let mut stem_families: Vec<TemplateKind> = Vec::new();
    if !p.express && matches!(class, SyncClass::Free | SyncClass::Ramp) {
        if folded {
            stem_families.push(TemplateKind::HalfDoubleTime);
        }
        if class == SyncClass::Free {
            if p.a.vocal_lines().is_some() && p.b.vocal_lines().is_some() {
                stem_families.push(TemplateKind::VocalSafeBlend);
            }
            if stems {
                stem_families.push(TemplateKind::PartSwap);
                stem_families.push(TemplateKind::DrumsBridge);
                stem_families.push(TemplateKind::AcapellaBridge);
            }
        }
    }
    for &template in &stem_families {
        for length in [16, 32] {
            lengths.push((template, length));
        }
    }
    // Each length with the bass handovers it allows (ADR 0033): a quick blend swaps at its
    // middle; a blend of 32 beats or more may swap early, in the middle or late.
    let mut options: Vec<(TemplateKind, u32, TechniqueParams)> = Vec::new();
    for &(template, length) in &lengths {
        if template == TemplateKind::AcapellaBridge {
            for direction in AcapellaDirection::ALL {
                let params = TechniqueParams {
                    acapella: Some(direction),
                    ..TechniqueParams::default()
                };
                options.push((template, length, params));
            }
        } else if matches!(
            template,
            TemplateKind::PartSwap | TemplateKind::DrumsBridge | TemplateKind::QuickBlend
        ) {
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
        let Some(exit_bar) = exit.bar.filter(|&b| exit.half || p.a.is_phrase_start(b)) else {
            continue;
        };
        let Some(a0) = p.a.downbeat_index(exit_bar) else {
            continue;
        };
        for entry in entries {
            let Some(entry_bar) = entry.bar.filter(|&b| entry.half || p.b.is_phrase_start(b))
            else {
                continue;
            };
            let Some(b0) = p.b.downbeat_index(entry_bar) else {
                continue;
            };
            for &(template, length, params) in &options {
                if !exit.fits(template) || !entry.fits(template) {
                    continue;
                }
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
                if !stem_fits(p, template, &params, (a0, b0, ratio), length) {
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
                let moment = cue_cost(cfg, template, exit, entry)
                    + misfit(cfg, p, template, exit, entry, Some(a_end));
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
                                link: None,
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

/// Where the parts of a stem technique change hands, in master beats from the pivot (TX-06),
/// as the compiler writes them and the preconditions check them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Handover {
    /// Beats per bar of A.
    pub(crate) bar: f64,
    /// The middle of the overlap, on a bar.
    pub(crate) half: f64,
    /// Three quarters in, on a bar.
    pub(crate) three_quarters: f64,
}

impl Handover {
    pub(crate) fn of(a: &Prepared, length: u32) -> Self {
        let bar = f64::from(a.grid().map_or(4, |g| g.beats_per_bar.max(1)));
        let len = f64::from(length);
        let on_bar = |x: f64| ((x / bar).round() * bar).clamp(bar, (len - bar).max(bar));
        Self {
            bar,
            half: on_bar(len / 2.0),
            three_quarters: on_bar(len * 0.75),
        }
    }
}

/// Where the vocals change hands in a technique that moves them (TX-06), master beats from the
/// pivot: A's vocal is out by `a_out` (it fades over the quarter beat before), B's vocal is in
/// by `b_in` (it rises over the beat before). `None` where the technique leaves a vocal to the
/// song's own fader.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct VocalMarks {
    pub(crate) a_out: Option<f64>,
    pub(crate) b_in: Option<f64>,
}

/// A line edge this close to a handover counts as on it: a quarter beat, seconds.
fn edge_tolerance(t: &Prepared) -> f64 {
    t.beat_period().unwrap_or(0.5) / 4.0
}

/// Whether one of `t`'s lines sounds across its own second `x` (unknown lines: it may).
fn crosses(t: &Prepared, x: Option<f64>) -> bool {
    let tol = edge_tolerance(t);
    match (t.vocal_lines(), x) {
        (Some(lines), Some(x)) => lines.iter().any(|&(s, e)| s < x - tol && e > x + tol),
        _ => true,
    }
}

/// The master beat (whole, from the pivot at A's beat `a0`) by which the line of A sounding
/// at master beat `x` has ended; `x` when none sounds there. `None` when A's lines or beats are
/// unknown.
fn line_end_from(a: &Prepared, a0: usize, x: f64) -> Option<f64> {
    let lines = a.vocal_lines()?;
    let t = a.beat_time(a0 as f64 + x)?;
    let tol = edge_tolerance(a);
    match lines.iter().find(|&&(s, e)| s < t - tol && e > t + tol) {
        None => Some(x),
        Some(&(_, end)) => {
            let mut m = x;
            loop {
                let bt = a.beat_time(a0 as f64 + m)?;
                if bt >= end - tol {
                    return Some(m);
                }
                m += 1.0;
            }
        }
    }
}

/// The vocal marks of `template` from A's beat `a0` and B's beat `b0` at `ratio` B beats per
/// A beat over `length` beats (TX-06), or `None` when the technique does not fit there: the
/// preconditions on the vocal lines each family states.
pub(crate) fn vocal_marks(
    a: &Prepared,
    b: &Prepared,
    template: TemplateKind,
    params: &TechniqueParams,
    (a0, b0, ratio): (usize, usize, f64),
    length: u32,
) -> Option<VocalMarks> {
    let stems = a.has_stems() && b.has_stems();
    let h = Handover::of(a, length);
    let len = f64::from(length);
    let a_time = |m: f64| a.beat_time(a0 as f64 + m);
    let b_time = |m: f64| b.beat_time(b0 as f64 + ratio * m);
    let sings = |t: &Prepared, from: Option<f64>, to: Option<f64>| match (from, to) {
        (Some(f), Some(e)) => sings_in(t, f, e),
        _ => true,
    };
    let on_bar_after = |m: f64| (m / h.bar).ceil() * h.bar;
    match template {
        TemplateKind::VocalSafeBlend => {
            a.vocal_lines()?;
            b.vocal_lines()?;
            if stems {
                // A's vocal ends with its line at the middle (or before the one starting
                // there); B's comes in on the next bar line, after the middle.
                let e = line_end_from(a, a0, h.half)?;
                let v = on_bar_after(e).max(h.half);
                (v + 1.0 <= len).then_some(VocalMarks {
                    a_out: Some(e),
                    b_in: Some(v + 1.0),
                })
            } else {
                // Only the timing keeps the vocals apart: A sings nothing from B's vocal entry
                // (a bar after A's last line before the middle) to the end, and B nothing
                // before it.
                let e = line_end_from(a, a0, h.half)?;
                let v = on_bar_after(e).max(h.half) + h.bar;
                (v <= len
                    && !sings(a, a_time(v - h.bar), a_time(len))
                    && !sings(b, b_time(0.0), b_time(v - h.bar)))
                .then_some(VocalMarks {
                    a_out: None,
                    b_in: Some(v),
                })
            }
        }
        // A's vocal leaves with its music three quarters in, or at the end of the line it is
        // singing there; B's a beat later.
        TemplateKind::PartSwap => {
            let e = line_end_from(a, a0, h.three_quarters)?;
            // The music leaves a beat after the vocal, a beat before the end at the latest.
            (stems && e <= len - 2.0).then_some(VocalMarks {
                a_out: Some(e),
                b_in: Some(e + 1.0),
            })
        }
        // A's pitched parts leave at the middle, never mid-line, as B's music and vocal arrive.
        TemplateKind::DrumsBridge => (stems
            && a.vocal_lines().is_some()
            && !crosses(a, a_time(h.half)))
        .then_some(VocalMarks {
            a_out: Some(h.half),
            b_in: Some(h.half + 1.0),
        }),
        TemplateKind::AcapellaBridge if stems => match params.acapella? {
            // A sings across the middle, alone over B's music for at least two beats; its line
            // ends a beat before the end, where B's vocal comes in, and no other starts.
            AcapellaDirection::Outgoing => {
                a.vocal_lines()?;
                if !crosses(a, a_time(h.half)) {
                    return None;
                }
                let e = line_end_from(a, a0, h.half)?;
                let tol = edge_tolerance(a);
                let next = a_time(e).map(|t| t + tol);
                let end = a_time(len).map(|t| t - tol);
                (e >= h.half + 2.0 && e <= len - 1.0 && !sings(a, next, end)).then_some(
                    VocalMarks {
                        a_out: Some(e),
                        b_in: Some(len),
                    },
                )
            }
            // A is silent from a bar before the pivot to the end; B sings in the first half,
            // over A's music.
            AcapellaDirection::Incoming => {
                a.vocal_lines()?;
                b.vocal_lines()?;
                (!sings(a, a_time(-h.bar), a_time(len))
                    && sings_in_opt(b, b_time(0.0), b_time(h.half)))
                .then_some(VocalMarks {
                    a_out: Some(0.0),
                    b_in: Some(1.0),
                })
            }
        },
        _ => None,
    }
}

/// Where the parts of a mashup passage change hands (TX-07), master beats from the pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MashupMarks {
    /// The instrumentals hand over by here (outgoing: the end of the passage's first bar;
    /// incoming: the end of the passage).
    pub(crate) swap: f64,
    /// A's vocal is out by here (outgoing: the end of its line at the passage's end;
    /// incoming: the pivot).
    pub(crate) a_out: f64,
    /// B's vocal is in by here (outgoing: the bar line after A's vocal; incoming: the pivot).
    pub(crate) b_in: f64,
    /// The overlap, master beats.
    pub(crate) len: u32,
}

/// The marks of a mashup passage of `params` from A's beat `a0` and B's beat `b0` at
/// `ratio` B beats per A beat (TX-07), or `None` when the vocals do not allow it there:
/// outgoing, A's line at the passage's end must end within two bars; incoming, A must be
/// between lines at the pivot and B sing in the passage.
pub(crate) fn mashup_marks(
    a: &Prepared,
    b: &Prepared,
    params: &TechniqueParams,
    (a0, b0, ratio): (usize, usize, f64),
) -> Option<MashupMarks> {
    let m = params.mashup?;
    a.vocal_lines()?;
    b.vocal_lines()?;
    let bar = f64::from(a.grid()?.beats_per_bar.max(1));
    let a_time = |m: f64| a.beat_time(a0 as f64 + m);
    let b_time = |m: f64| b.beat_time(b0 as f64 + ratio * m);
    match params.acapella? {
        AcapellaDirection::Outgoing => {
            let passage = f64::from(m.bars) * bar;
            let a_out = line_end_from(a, a0, passage)?;
            if a_out > passage + 2.0 * bar {
                return None;
            }
            // B's vocal rises over the beat before the next bar line; a line A starts after
            // its vocal is out is never heard (its lane is down), so none is cut.
            let v = ((a_out + 1.0) / bar).ceil() * bar;
            Some(MashupMarks {
                swap: bar,
                a_out,
                b_in: v,
                len: v as u32,
            })
        }
        AcapellaDirection::Incoming => {
            let b_bar = f64::from(b.grid()?.beats_per_bar.max(1));
            let passage = (f64::from(m.bars) * b_bar / ratio.max(1e-6) / bar).round() * bar;
            (passage >= 2.0 * bar
                && !crosses(a, a_time(0.0))
                && sings_in_opt(b, b_time(0.0), b_time(passage)))
            .then_some(MashupMarks {
                swap: passage,
                a_out: 0.0,
                b_in: 0.0,
                len: passage as u32,
            })
        }
    }
}

/// Mashup passages from the map's entries for the pair (TX-07): each entry fixes the pivot
/// (the passage's first bar in each song), the direction, the length and the instrumental's
/// shift; the passage is offered where the clock, the stretch limit, the vocal lines and A's
/// exit rules allow it. The map's score, not the key labels, prices the notes; the audition
/// still judges the key clash and the vocals (S9, S6).
fn mashup(p: &PairInput<'_>, cfg: &PlannerConfig, ratio: f64, out: &mut Best) {
    if p.express || !cfg.mashup.enabled {
        return;
    }
    if !(p.a.has_stems() && p.b.has_stems()) {
        return;
    }
    let max_shift = i16::from(cfg.mashup.max_shift_semitones);
    for fit in p.mashups {
        let (direction, a_bar, b_bar, fit_ratio, shift) =
            if fit.vocal == p.a.id() && fit.music == p.b.id() && fit.vocal_leaves {
                (
                    AcapellaDirection::Outgoing,
                    fit.vocal_bar,
                    fit.music_bar,
                    fit.beats_ratio,
                    fit.shift,
                )
            } else if fit.vocal == p.b.id() && fit.music == p.a.id() && !fit.vocal_leaves {
                (
                    AcapellaDirection::Incoming,
                    fit.music_bar,
                    fit.vocal_bar,
                    1.0 / fit.beats_ratio.max(1e-6),
                    0,
                )
            } else {
                continue;
            };
        if (fit_ratio - ratio).abs() > 1e-6 {
            continue;
        }
        let pitch = i16::from(p.a_pitch) + i16::from(shift);
        let Ok(pitch) = i8::try_from(pitch) else {
            continue;
        };
        if i16::from(pitch).abs() > max_shift {
            continue;
        }
        let (Some(a0), Some(b0)) = (p.a.downbeat_index(a_bar), p.b.downbeat_index(b_bar)) else {
            continue;
        };
        let params = TechniqueParams {
            acapella: Some(direction),
            mashup: Some(dj_core::transition::MashupParams {
                bars: fit.bars,
                score: fit.score,
            }),
            ..TechniqueParams::default()
        };
        let Some(marks) = mashup_marks(p.a, p.b, &params, (a0, b0, ratio)) else {
            continue;
        };
        let length = marks.len;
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
        let (Some(exit_s), Some(entry_s)) = (p.a.bar_time(a_bar), p.b.bar_time(b_bar)) else {
            continue;
        };
        if clock.max_deviation > stretch_limit(p, cfg, exit_s, entry_s) {
            continue;
        }
        let (Some(a_start), Some(a_end), Some(b_free)) = (
            clock.a_ramp_start(p.a),
            p.a.beat_time(a0 as f64 + f64::from(length)),
            clock.b_native_from(p.b),
        ) else {
            continue;
        };
        if a_start < p.a_free_from_s - EPS_S
            || a_end > p.a.audible().1 + EPS_S
            || b_free > p.b.audible().1
        {
            continue;
        }
        // A skip (TX-12) takes a passage only when the whole of it, ramp included, lies in its
        // window: the outgoing song is gone within the wait the skip promised. It leaves when
        // asked, not after its hooks.
        match p.window {
            Some((lo, hi)) if a_start < lo - EPS_S || a_end > hi + EPS_S => continue,
            None if a_end < exit_from(p, cfg) => continue,
            _ => {}
        }
        let technique = cfg.templates.get(TemplateKind::MashupPassage).base
            + cfg.mashup.misfit_cost * (1.0 - f64::from(fit.score)).max(0.0);
        let level = level_cost(cfg, p, a_start.min(exit_s), b_free);
        let penalty = if pitch != 0 {
            cfg.key.pitch_shift_penalty
        } else {
            0.0
        };
        let period = p.a.beat_period().unwrap_or(0.5);
        offer(
            out,
            cfg,
            p,
            Choice {
                risky: false,
                spec: TransitionSpec {
                    template: TemplateKind::MashupPassage,
                    express: false,
                    outgoing: p.a.id(),
                    incoming: p.b.id(),
                    outgoing_bar: Some(a_bar),
                    outgoing_s: exit_s,
                    incoming_bar: Some(b_bar),
                    incoming_s: entry_s,
                    length_beats: length,
                    length_s: f64::from(length) * period,
                    tempo: TempoPlan::Synced {
                        beats_ratio: ratio,
                        ramp_before_beats: clock.before,
                        ramp_after_beats: clock.after,
                    },
                    pitch_shift_semitones: pitch,
                    params,
                    link: None,
                },
                cost: technique + level + penalty,
                parts: parts(technique, 0.0, 0.0, level, (0.0, penalty)),
                b_free_from_s: b_free,
                tempo_gap: None,
            },
        );
    }
}

/// Whether `t` sings somewhere in `from..to` (unknown times: no).
fn sings_in_opt(t: &Prepared, from: Option<f64>, to: Option<f64>) -> bool {
    match (from, to) {
        (Some(f), Some(e)) => sings_in(t, f, e),
        _ => false,
    }
}

/// Whether a technique that uses the stems or the vocal lines may play this pair here
/// (TX-06), beyond what every synced technique needs.
fn stem_fits(
    p: &PairInput<'_>,
    template: TemplateKind,
    params: &TechniqueParams,
    at: (usize, usize, f64),
    length: u32,
) -> bool {
    match template {
        TemplateKind::VocalSafeBlend
        | TemplateKind::PartSwap
        | TemplateKind::DrumsBridge
        | TemplateKind::AcapellaBridge => {
            vocal_marks(p.a, p.b, template, params, at, length).is_some()
        }
        TemplateKind::HalfDoubleTime => (at.2 - 1.0).abs() > 1e-6,
        _ => true,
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
                    link: None,
                };
            // Echo-out: A's echo builds before the pivot; B lands on its one there. Each delay
            // and tail of the grid (ADR 0033); the express one keeps the shortest of each.
            let build = if p.express {
                tr.express_echo_build_beats
            } else {
                tr.echo_build_beats
            };
            if exit.time - f64::from(build) * period >= free - EPS_S
                && exit.fits(TemplateKind::EchoOut)
                && entry.fits(TemplateKind::EchoOut)
            {
                let t = TemplateKind::EchoOut;
                let moment = cue_cost(cfg, t, exit, entry) + misfit(cfg, p, t, exit, entry, None);
                let base = cfg.templates.get(t).base;
                let level = level_cost(cfg, p, exit.time - f64::from(build) * period, entry.time);
                // The vocal-only form needs a line of A in the build to echo (TX-06).
                let sings = sings_in(p.a, exit.time - f64::from(build) * period, exit.time);
                for echo in echo_options(cfg, p.a, p.express) {
                    if echo.is_some_and(|e| e.vocal_only) && !sings {
                        continue;
                    }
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
                    || !exit.fits(TemplateKind::CutOnOne)
                    || !entry.fits(TemplateKind::CutOnOne)
                    || !meter_trusted(p.a, cfg)
                    || !meter_trusted(p.b, cfg)
                    || exit.time - gap_s - xf < free - EPS_S
                {
                    continue;
                }
                let t = TemplateKind::CutOnOne;
                let moment = cue_cost(cfg, t, exit, entry) + misfit(cfg, p, t, exit, entry, None);
                let base = cfg.templates.get(t).base;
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
            let fits = exit.fits(TemplateKind::FilterFade) && entry.fits(TemplateKind::FilterFade);
            let fade = if !fits {
                None
            } else if let Some(b_end) = p.b.beatless_until(entry.time) {
                // B starts in its beatless stretch on one of its phrase starts (S10): the
                // latest one that leaves room for the shortest fade. The fade lasts at most
                // `cap`; where A has filtered away, B's intro carries the mix alone until its
                // beat, so it must be loud enough to. Never past B's entry window
                // (`entry_until_fraction`) unless the entry itself is: in a song beatless for
                // most of its length the latest phrase start lay near its end, and B played
                // 17 to 36 s from 70 % of its length before the next transition (TX-13).
                let min_s = f64::from(tr.filter_fade_min_beats) * period;
                let (b_start, b_stop) = p.b.audible();
                let latest = (b_start + cfg.selection.entry_until_fraction * (b_stop - b_start))
                    .max(entry.time);
                let b_in = p
                    .b
                    .phrase_starts
                    .iter()
                    .rev()
                    .filter_map(|&bar| p.b.bar_time(bar))
                    .find(|&t| {
                        t >= entry.time - EPS_S && t <= latest + EPS_S && t + min_s <= b_end + EPS_S
                    });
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
                    let moment = cue_cost(cfg, t, exit, entry)
                        + misfit(cfg, p, t, exit, entry, Some(exit.time + length_s));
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
        if exit.time + len > a_end || !exit.fits(t) {
            continue;
        }
        for entry in entries.iter().filter(|e| e.fits(t)) {
            let base = cfg.templates.get(t).base;
            let moment = cue_cost(cfg, t, exit, entry)
                + misfit(cfg, p, t, exit, entry, Some(exit.time + len));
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
        link: None,
    }
}

/// Whether `t` has a vocal line sounding somewhere in `from..to` (its own seconds).
fn sings_in(t: &Prepared, from: f64, to: f64) -> bool {
    t.vocal_lines()
        .is_some_and(|l| l.iter().any(|&(s, e)| s < to && e > from))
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
    // With A's stems, each echo also in its vocal-only form (TX-06).
    let forms: &[bool] = if a.has_stems() {
        &[false, true]
    } else {
        &[false]
    };
    for &delay_beats in &tr.echo_delays_beats {
        for &tail_bars in &tr.echo_tail_bars {
            for &vocal_only in forms {
                out.push(Some(EchoParams {
                    delay_beats,
                    feedback: echo_feedback(tr.echo_tail_decay_db, delay_beats, tail_bars, bpb),
                    tail_bars,
                    vocal_only,
                }));
            }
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
    let t = TemplateKind::PlainCrossfade;
    let entry = entries
        .iter()
        .find(|e| e.fits(t))
        .copied()
        .unwrap_or(Point::plain(None, p.b.audible().0, 0.0));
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

//! What the planner does with an audition (TX-04, ADR 0034): which candidates to render, how to
//! repair one that failed, and which to play once their measurements are in.
//!
//! Pure, like the rest of the planner: rendering and measuring happen elsewhere (`dj-audit`'s
//! audition), and come back here as [`Verdict`]s. A repair is never an edit the planner could
//! not have made itself: it is another of the planner's own options for the same pair, chosen
//! by the change the repair table asks for.

use std::sync::Arc;

use dj_core::transition::{TemplateKind, TempoPlan, TransitionSpec};
use serde::{Deserialize, Serialize};

use crate::PlanError;
use crate::sequence::{Planner, SetState, Step, within};
use crate::templates::{self, PairInput};
use crate::track::Prepared;

/// A gate a render failed (the audit's scorecard, ADR 0022), as the planner reads it.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// S1: the mix dips below the quieter song's body.
    Hole,
    /// S2: the mix jumps beyond what the songs do on their own.
    Jump,
    /// S3: the outgoing song is left below its body.
    ExitBelowBody,
    /// S4: the incoming song has arrived below its body.
    EntryBelowBody,
    /// S5: two basslines at full level.
    BassClash,
    /// S6: two voices at once.
    VocalClash,
    /// S11: the outgoing vocal is cut mid-line.
    VocalCut,
    /// S7: the drum parts do not line up.
    BeatOffset,
    /// S8: the downbeats do not line up.
    Downbeats,
    /// S9: clashing keys both audible.
    KeyClash,
    /// S10: exit or entry off the phrase.
    OffPhrase,
    /// S16: a declared moment does not land.
    Landing,
    /// S17: a seam clicks.
    Seam,
    /// S12: too much stretch or pitch.
    Stretch,
}

/// What rendering a candidate measured (TX-04): the faults, and the numbers the planner's cost
/// otherwise predicts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Verdict {
    /// Gates it failed; empty when it meets every one.
    pub faults: Vec<Fault>,
    /// The scorecard's score, 0 to 100.
    pub score: f32,
    /// S1, LU.
    pub hole_lu: f32,
    /// S2, dB.
    pub jump_db: f32,
    /// S5, beats.
    pub bass_clash_beats: f32,
}

impl Verdict {
    /// Every gate met.
    pub fn passed(&self) -> bool {
        self.faults.is_empty()
    }
}

/// How a transition's plan was settled.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Rendered and measured before it played.
    Auditioned,
    /// Planned from the prediction alone: audition was off, out of time or memory, or a song
    /// could not be decoded in time.
    #[default]
    Predicted,
}

/// What a record or an audit keeps of an audition (TX-04).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AuditionNote {
    /// Auditioned or predicted.
    pub mode: Mode,
    /// Why it was predicted, when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Renders made.
    pub renders: u32,
    /// The repairs that made what plays, oldest first; empty when it played as planned.
    #[serde(default)]
    pub repairs: Vec<String>,
    /// Every candidate tried, in order.
    #[serde(default)]
    pub candidates: Vec<CandidateNote>,
    /// Index in `candidates` of what plays.
    #[serde(default)]
    pub chosen: Option<usize>,
}

/// One candidate of an audition, as kept.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct CandidateNote {
    /// Its variant.
    pub variant: String,
    /// The repair that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<String>,
    /// Gates it failed.
    #[serde(default)]
    pub failures: Vec<String>,
    /// It was rendered.
    pub rendered: bool,
    /// Its measured hole, LU.
    #[serde(default)]
    pub hole_lu: Option<f32>,
    /// Its measured jump, dB.
    #[serde(default)]
    pub jump_db: Option<f32>,
}

/// An audition's result for the live session (TX-04): which transition the prediction chose,
/// what plays instead (the same when it passed, or when it is predicted), and the note the
/// record keeps. It arrives as a command, so the command log replays it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AuditionResult {
    /// The transition the prediction chose, which this settles.
    pub predicted: TransitionSpec,
    /// What plays.
    pub plays: TransitionSpec,
    /// What the audition did.
    pub note: AuditionNote,
}

// Commands compare by value; a spec's times are never NaN.
impl Eq for AuditionResult {}

/// One change of the repair table (ADR 0034, `docs/m10/3-engine-transitions.md` 1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Repair {
    /// Enter the incoming song a bar or more later (hole, entry below body, a moment that does
    /// not land, two voices).
    LaterEntry,
    /// The same move over more beats: hold the outgoing song longer, lengthen the rise (hole,
    /// jump).
    Longer,
    /// Hand the bass over earlier (bass clash).
    EarlierBassSwap,
    /// Echo the outgoing song out from the same exit (a vocal cut, two voices).
    EchoOut,
    /// Leave the outgoing song later (a vocal cut).
    LaterExit,
    /// Leave from the same exit without beat-matching (drums or downbeats off).
    Unsynced,
    /// Shift the incoming song by another semitone or two (key clash).
    PitchShift,
    /// The same move over fewer beats: less tonal overlap (key clash).
    Shorter,
    /// Another family from the same exit (anything else).
    OtherFamily,
    /// A mashup passage with two voices or a key clash (TX-07): the acapella bridge in the
    /// same direction, the passage's shorter form.
    AcapellaBridge,
    /// A mashup passage whose acapella bridge did not help (TX-07): a blend with a bass swap.
    Blend,
}

impl Repair {
    /// Its name in records and reports.
    pub const fn name(self) -> &'static str {
        match self {
            Repair::LaterEntry => "later_entry",
            Repair::Longer => "longer",
            Repair::EarlierBassSwap => "earlier_bass_swap",
            Repair::EchoOut => "echo_out",
            Repair::LaterExit => "later_exit",
            Repair::Unsynced => "unsynced",
            Repair::PitchShift => "pitch_shift",
            Repair::Shorter => "shorter",
            Repair::OtherFamily => "other_family",
            Repair::AcapellaBridge => "acapella_bridge",
            Repair::Blend => "blend",
        }
    }
}

/// The repairs for `fault`, in the order the table tries them.
fn table(fault: Fault) -> &'static [Repair] {
    use Repair::*;
    match fault {
        Fault::Hole => &[LaterEntry, Longer, OtherFamily],
        Fault::EntryBelowBody | Fault::Landing => &[LaterEntry, OtherFamily],
        Fault::Jump => &[Longer, OtherFamily],
        Fault::BassClash => &[EarlierBassSwap, Unsynced],
        Fault::VocalClash => &[LaterEntry, EchoOut],
        Fault::VocalCut => &[LaterExit, EchoOut],
        Fault::BeatOffset | Fault::Downbeats => &[Unsynced],
        Fault::KeyClash => &[PitchShift, Shorter, EchoOut],
        Fault::ExitBelowBody | Fault::OffPhrase | Fault::Seam | Fault::Stretch => &[OtherFamily],
    }
}

const EPS_S: f64 = 1e-3;

fn synced(s: &TransitionSpec) -> bool {
    matches!(s.tempo, TempoPlan::Synced { .. })
}

fn swap_rank(s: &TransitionSpec) -> Option<u8> {
    s.params
        .bass_swap
        .map(|p| (p.fraction() * 4.0).round() as u8)
}

/// Whether option `o` is repair `r` of `c`, the candidate, with `bar_s` the incoming song's bar.
fn is_repair(r: Repair, c: &TransitionSpec, o: &TransitionSpec, bar_s: f64) -> bool {
    let same_exit = (o.outgoing_s - c.outgoing_s).abs() < EPS_S;
    let same_entry = (o.incoming_s - c.incoming_s).abs() < EPS_S;
    let same_family = o.template == c.template;
    match r {
        Repair::LaterEntry => {
            same_family && same_exit && o.incoming_s >= c.incoming_s + bar_s - EPS_S
        }
        Repair::Longer => same_family && same_exit && same_entry && o.length_beats > c.length_beats,
        Repair::EarlierBassSwap => {
            same_family
                && same_exit
                && same_entry
                && o.length_beats == c.length_beats
                && matches!((swap_rank(o), swap_rank(c)), (Some(x), Some(y)) if x < y)
        }
        Repair::EchoOut => o.template == TemplateKind::EchoOut && same_exit,
        Repair::LaterExit => same_family && o.outgoing_s > c.outgoing_s + EPS_S,
        Repair::Unsynced => !synced(o) && same_exit && o.template != TemplateKind::PlainCrossfade,
        Repair::PitchShift => {
            same_family
                && same_exit
                && same_entry
                && o.length_beats == c.length_beats
                && o.pitch_shift_semitones != c.pitch_shift_semitones
        }
        Repair::Shorter => {
            same_family && same_exit && same_entry && o.length_beats < c.length_beats
        }
        Repair::OtherFamily => !same_family && same_exit,
        Repair::AcapellaBridge => {
            o.template == TemplateKind::AcapellaBridge && o.params.acapella == c.params.acapella
        }
        Repair::Blend => o.template == TemplateKind::BlendBassSwap,
    }
}

impl Planner {
    /// The candidates an audition renders for the next transition (TX-04): `chosen` (the
    /// planner's pick by prediction) first, then the next cheapest options into the same song
    /// after what was just played, at most `k` in all.
    ///
    /// # Errors
    ///
    /// When the state's current track or the chosen one is unknown.
    pub fn audition_candidates(
        &self,
        state: &SetState,
        chosen: &Step,
        k: usize,
    ) -> Result<Vec<Step>, PlanError> {
        if chosen.transition.express || k <= 1 {
            return Ok(vec![chosen.clone()]);
        }
        let others = self.techniques_with_alternates(state, chosen.track)?;
        Ok(shortlist(chosen, others, k))
    }

    /// [`Planner::audition_candidates`] for a skip (TX-12): the others are the options whose
    /// whole move lies inside the skip's `window` (seconds of the outgoing song), as
    /// [`Planner::skip`] chose among them, so whatever the audition picks still leaves within
    /// the wait the skip promised. Any family that offers itself inside the window is among
    /// them.
    ///
    /// # Errors
    ///
    /// When the state's current track or the chosen one is unknown.
    pub fn skip_audition_candidates(
        &self,
        state: &SetState,
        chosen: &Step,
        k: usize,
        window: (f64, f64),
    ) -> Result<Vec<Step>, PlanError> {
        if chosen.transition.express || k <= 1 {
            return Ok(vec![chosen.clone()]);
        }
        let (a, b) = self.pair_tracks(state, chosen.track)?;
        let mut input = self.pair_input(state, &a, &b, false);
        input.window = Some(window);
        let options = within(templates::options(&input, self.config()), window);
        let others = self.as_steps(state, chosen.track, options);
        Ok(shortlist(chosen, others, k))
    }

    /// [`Planner::step_with`] for a skip's `window` (TX-12): the step that plays `spec`, if it
    /// is one of the planner's own options for the pair inside the window.
    pub fn skip_step_with(
        &self,
        state: &SetState,
        spec: &TransitionSpec,
        window: (f64, f64),
    ) -> Option<Step> {
        self.window_steps(state, spec.incoming, spec.express, window)
            .ok()?
            .into_iter()
            .find(|s| same_move(&s.transition, spec))
            .map(|s| Step {
                transition: spec.clone(),
                ..s
            })
    }

    /// Every feasible option from the current track into `to` inside a skip's `window`, as
    /// steps with their whole cost after what was just played, cheapest first.
    fn window_steps(
        &self,
        state: &SetState,
        to: dj_core::ids::TrackId,
        express: bool,
        window: (f64, f64),
    ) -> Result<Vec<Step>, PlanError> {
        let (a, b) = self.pair_tracks(state, to)?;
        let mut input = self.pair_input(state, &a, &b, express);
        input.window = Some(window);
        let options = within(templates::all_options(&input, self.config()), window);
        Ok(self.as_steps(state, to, options))
    }
}

/// Whether `x` and `y` play the same move: equal but for the link (TX-13). The link is a
/// name for the move, given where the option was found clean (TX-11): an option the audition's
/// short list took from the pruned per-family list was never predicted there, so it could carry
/// a link that the same option, predicted in the full list, does not. The soak on real music
/// found the session refusing such an audition ("not an option of the pair").
fn same_move(x: &TransitionSpec, y: &TransitionSpec) -> bool {
    TransitionSpec {
        link: None,
        ..x.clone()
    } == TransitionSpec {
        link: None,
        ..y.clone()
    }
}

/// `chosen` first, then the cheapest of `others` that differ from it (by cost, then variant),
/// at most `k` in all.
fn shortlist(chosen: &Step, mut others: Vec<Step>, k: usize) -> Vec<Step> {
    let mut out = vec![chosen.clone()];
    others.retain(|s| s.transition != chosen.transition);
    others.sort_by(|x, y| {
        x.cost
            .total_cmp(&y.cost)
            .then_with(|| x.transition.variant().cmp(&y.transition.variant()))
    });
    out.extend(others.into_iter().take(k.saturating_sub(1)));
    out
}

impl Planner {
    /// The repairs of `candidate` for what its render failed (`faults`, in the order measured
    /// is fine: the table's order decides): each a pure change, another of the planner's own
    /// options for the same pair, the cheapest that makes the change with its variety part
    /// after what was just played (TX-03), the plain crossfade last. At most one per kind of
    /// repair, in the table's order except that a repair breaking a variety rule (the last
    /// variant again, a family a third time, a moment over the budget) goes last; never
    /// `candidate` itself nor anything in `tried`.
    ///
    /// # Errors
    ///
    /// When the state's current track or the candidate's is unknown.
    pub fn repairs(
        &self,
        state: &SetState,
        candidate: &Step,
        faults: &[Fault],
        tried: &[TransitionSpec],
    ) -> Result<Vec<(Repair, Step)>, PlanError> {
        self.repairs_in(state, candidate, faults, tried, None)
    }

    /// [`Planner::repairs`] for a skip (TX-12): drawn from the options inside the skip's
    /// `window` (seconds of the outgoing song), so a repaired skip still leaves within its
    /// wait, and [`Planner::skip_step_with`] finds what it chose.
    ///
    /// # Errors
    ///
    /// When the state's current track or the candidate's is unknown.
    pub fn skip_repairs(
        &self,
        state: &SetState,
        candidate: &Step,
        faults: &[Fault],
        tried: &[TransitionSpec],
        window: (f64, f64),
    ) -> Result<Vec<(Repair, Step)>, PlanError> {
        self.repairs_in(state, candidate, faults, tried, Some(window))
    }

    fn repairs_in(
        &self,
        state: &SetState,
        candidate: &Step,
        faults: &[Fault],
        tried: &[TransitionSpec],
        window: Option<(f64, f64)>,
    ) -> Result<Vec<(Repair, Step)>, PlanError> {
        let mut faults = faults.to_vec();
        faults.sort();
        faults.dedup();
        if faults.is_empty() {
            return Ok(Vec::new());
        }
        let mut options = match window {
            Some(w) => {
                self.window_steps(state, candidate.track, candidate.transition.express, w)?
            }
            None => self.all_steps(state, candidate.track, candidate.transition.express)?,
        };
        // Cheapest with the variety part after what was just played (TX-03's terms, as the
        // first choice has them); the plain crossfade stays the last resort.
        let plain = |s: &Step| s.transition.template == TemplateKind::PlainCrossfade;
        options.sort_by(|x, y| {
            plain(x)
                .cmp(&plain(y))
                .then(x.cost.total_cmp(&y.cost))
                .then_with(|| x.transition.variant().cmp(&y.transition.variant()))
        });
        let b = self
            .prepared(candidate.track)
            .ok_or(PlanError::UnknownTrack(candidate.track))?;
        let bar_s = b.beat_period().unwrap_or(0.5)
            * f64::from(b.grid().map_or(4, |g| g.beats_per_bar.max(1)));
        let c = &candidate.transition;
        let mut out: Vec<(Repair, Step)> = Vec::new();
        for f in faults {
            // A mashup passage with two voices or a key clash takes its next-best forms
            // first (TX-07): the acapella bridge, then a blend.
            let list = if c.template == TemplateKind::MashupPassage
                && matches!(f, Fault::VocalClash | Fault::KeyClash)
            {
                &[Repair::AcapellaBridge, Repair::Blend][..]
            } else {
                table(f)
            };
            for &r in list {
                if out.iter().any(|(x, _)| *x == r) {
                    continue;
                }
                if let Some(o) = options.iter().find(|o| {
                    o.transition != *c
                        && !tried.contains(&o.transition)
                        && !out.iter().any(|(_, s)| s.transition == o.transition)
                        && is_repair(r, c, &o.transition, bar_s)
                }) {
                    out.push((r, o.clone()));
                }
            }
        }
        // A repair that breaks a variety rule (V2: the same variant twice, a family three times
        // in a row; V4: a moment over the budget) goes after the others, so the table's next
        // repair is tried first.
        out.sort_by_key(|(_, s)| self.breaks_variety(&state.recent, &s.transition));
        Ok(out)
    }

    /// Which auditioned candidate plays (TX-04): the first in the candidates' order that meets
    /// every gate; when none does, the one with the fewest failed gates, then the best score,
    /// then the earliest. Candidates without a verdict (not rendered) count only when no
    /// candidate was rendered: then the first plays, as predicted. `None` when `results` is
    /// empty.
    pub fn choose_auditioned(results: &[(Step, Option<Verdict>)]) -> Option<usize> {
        if let Some(i) = results
            .iter()
            .position(|(_, v)| v.as_ref().is_some_and(Verdict::passed))
        {
            return Some(i);
        }
        let rendered = results
            .iter()
            .enumerate()
            .filter_map(|(i, (_, v))| v.as_ref().map(|v| (i, v)))
            .min_by(|(i, x), (j, y)| {
                x.faults
                    .len()
                    .cmp(&y.faults.len())
                    .then_with(|| y.score.total_cmp(&x.score))
                    .then(i.cmp(j))
            })
            .map(|(i, _)| i);
        rendered.or_else(|| (!results.is_empty()).then_some(0))
    }

    /// The step from the current track that plays `spec`, if it is one of the planner's own
    /// options for the pair (an audition's result names it; TX-04).
    pub fn step_with(&self, state: &SetState, spec: &TransitionSpec) -> Option<Step> {
        self.all_steps(state, spec.incoming, spec.express)
            .ok()?
            .into_iter()
            .find(|s| same_move(&s.transition, spec))
            .map(|s| Step {
                transition: spec.clone(),
                ..s
            })
    }

    /// Every feasible option from the current track into `to` (not express), as steps with
    /// their whole cost after what was just played, in the order of their cost before variety
    /// (tests and tools that need a variant the per-family list does not show, TX-06).
    pub fn options(
        &self,
        state: &SetState,
        to: dj_core::ids::TrackId,
    ) -> Result<Vec<Step>, PlanError> {
        self.all_steps(state, to, false)
    }

    /// Every feasible option from the current track into `to`, as steps with their whole
    /// cost after what was just played, cheapest first.
    fn all_steps(
        &self,
        state: &SetState,
        to: dj_core::ids::TrackId,
        express: bool,
    ) -> Result<Vec<Step>, PlanError> {
        let (a, b) = self.pair_tracks(state, to)?;
        let input = self.pair_input(state, &a, &b, express);
        let options = templates::all_options(&input, self.config());
        Ok(self.as_steps(state, to, options))
    }

    /// Each family's cheapest option and its cheapest of another variant into `to`.
    fn techniques_with_alternates(
        &self,
        state: &SetState,
        to: dj_core::ids::TrackId,
    ) -> Result<Vec<Step>, PlanError> {
        let (a, b) = self.pair_tracks(state, to)?;
        let input = self.pair_input(state, &a, &b, false);
        let options = templates::options(&input, self.config());
        Ok(self.as_steps(state, to, options))
    }

    /// The song playing and `to`, prepared.
    fn pair_tracks(
        &self,
        state: &SetState,
        to: dj_core::ids::TrackId,
    ) -> Result<(Arc<Prepared>, Arc<Prepared>), PlanError> {
        let a = self
            .prepared(*state.history.last().ok_or(PlanError::NoTracks)?)
            .ok_or(PlanError::NoTracks)?;
        let b = self.prepared(to).ok_or(PlanError::UnknownTrack(to))?;
        Ok((a, b))
    }

    fn pair_input<'a>(
        &'a self,
        state: &SetState,
        a: &'a Prepared,
        b: &'a Prepared,
        express: bool,
    ) -> PairInput<'a> {
        PairInput {
            a,
            a_pitch: state.current_pitch,
            a_free_from_s: state.current_free_from_s,
            b,
            express,
            window: None,
            mashups: self.pair_mashups_of(a.id(), b.id()),
            teases: self.teases(),
        }
    }
}

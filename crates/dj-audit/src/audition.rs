//! Audition (TX-04, ADR 0034): before a transition plays, render its best candidates through
//! the offline engine, measure each with the audit's own scorecard, repair what fails, and let
//! the planner choose with the measurements.
//!
//! The planner never touches audio: it names the candidates and the repairs
//! ([`Planner::audition_candidates`], [`Planner::repairs`]) and chooses from the verdicts
//! ([`Planner::choose_auditioned`]). This module does the rest, deterministically: the offline
//! engine renders the same candidate to the same bits, and the work per transition is bounded
//! by a count of renders, not by time, wherever a set must come out the same every time (an
//! audit, `dj render --auto`). The live process adds a time budget; what it chose is recorded.
//!
//! One pass per candidate: the engine renders only the two songs' clips, only around the
//! transition, and hands over each deck's own signal with the mix, so the songs alone and the
//! mix are measured together ([`dj_engine::render_range_tapped`]). Each song's body level, which
//! the audit takes from a render of its whole clip, comes from the song's own audio over the
//! span its clip plays, measured once per song by the same meter and moved by the clip's trim.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use dj_core::analysis::TrackAnalysis;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::Clip;
use dj_core::transition::ClipRole;
use dj_engine::{
    EngineError, RenderRange, StemLoader, TrackBuffer, TrackLoader, render_range_tapped,
    render_range_tapped_with_stems,
};
pub use dj_planner::audition::{AuditionNote, CandidateNote, Mode};
use dj_planner::{
    Fault, PlacedTransition, Planner, Repair, SetPlan, SetState, Step, Verdict, compile,
};
use serde::{Deserialize, Serialize};

use crate::meter::{Curves, Meter, quantile};
use crate::metrics::{self, Bodies, Gates, Scorecard};
use crate::run::{AuditError, Lines, scorecard};
use crate::seams::SeamTaps;

/// Seconds rendered before what the scorecard reads, so the meters have settled (the
/// short-term loudness reads 3 s; only the momentary 0.4 s and the onsets are read there).
const WARM_UP_S: f64 = 1.0;
/// Songs whose audio and own curves the auditioner keeps (the outgoing and incoming songs and
/// the one after).
const KEEP_TRACKS: usize = 3;

/// The faults a scorecard shows, from its list of failed gates (the names `metrics::score`
/// gives them).
pub fn faults(sc: &Scorecard) -> Vec<Fault> {
    let mut out: Vec<Fault> = sc
        .failures
        .iter()
        .filter_map(|f| {
            let f = f.as_str();
            Some(if f.starts_with("hole") {
                Fault::Hole
            } else if f.starts_with("jump") {
                Fault::Jump
            } else if f.starts_with("exit or entry off the phrase") {
                Fault::OffPhrase
            } else if f.starts_with("exit below body") {
                Fault::ExitBelowBody
            } else if f.starts_with("entry below body") {
                Fault::EntryBelowBody
            } else if f.starts_with("bass clash") {
                Fault::BassClash
            } else if f.starts_with("vocal clash") {
                Fault::VocalClash
            } else if f.starts_with("vocal cut") {
                Fault::VocalCut
            } else if f.starts_with("beat offset") {
                Fault::BeatOffset
            } else if f.starts_with("downbeats") {
                Fault::Downbeats
            } else if f.starts_with("key clash") {
                Fault::KeyClash
            } else if f.starts_with("moment does not land") {
                Fault::Landing
            } else if f.starts_with("seam") {
                Fault::Seam
            } else if f.starts_with("stretch") || f.starts_with("pitch") {
                Fault::Stretch
            } else {
                return None;
            })
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// A scorecard as the planner reads it.
pub fn verdict(sc: &Scorecard) -> Verdict {
    Verdict {
        faults: faults(sc),
        score: sc.score,
        hole_lu: sc.hole_lu,
        jump_db: sc.jump_db,
        bass_clash_beats: sc.bass_clash_beats,
    }
}

/// What one render of a candidate measured.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rendered {
    /// The scorecard, as an audit of the set would give it (bodies from the songs' own audio).
    pub scorecard: Scorecard,
    /// The prediction for the same candidate (S15 against the audition): hole LU, jump dB.
    pub predicted: Option<(f64, f64)>,
    /// A digest of every bit of the rendered mix (FNV-1a over the samples): the same
    /// candidate renders to the same digest (ADR 0034).
    pub digest: u64,
    /// The mix's momentary loudness, LUFS, every 0.1 s, from `mix_start_s` (what a played
    /// transition's measurement keeps, FB-05).
    pub mix_momentary: Vec<f32>,
    /// Output time of `mix_momentary[0]` in the audition's render, seconds.
    pub mix_start_s: f64,
    /// Output time the transition starts in the audition's render, seconds.
    pub start_s: f64,
}

/// One candidate tried.
#[derive(Clone, Debug)]
pub struct Tried {
    /// The candidate.
    pub step: Step,
    /// What its render measured; `None` when it could not be rendered (it did not compile).
    pub rendered: Option<Rendered>,
    /// The repair that made it, and the index (in [`Outcome::tried`]) of what it repairs.
    pub repair: Option<(Repair, usize)>,
}

impl Tried {
    /// Its verdict, when rendered.
    pub fn verdict(&self) -> Option<Verdict> {
        self.rendered.as_ref().map(|r| verdict(&r.scorecard))
    }
}

/// An audition's result for one transition.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// What plays.
    pub step: Step,
    /// Auditioned or predicted.
    pub mode: Mode,
    /// Why it is predicted, when it is.
    pub reason: Option<String>,
    /// Every candidate rendered (or tried), in order.
    pub tried: Vec<Tried>,
    /// Index in `tried` of what plays (`None` when predicted).
    pub chosen: Option<usize>,
    /// Wall-clock seconds the audition took on its thread.
    pub seconds: f64,
}

impl Outcome {
    /// A prediction-only outcome.
    pub fn predicted(step: Step, reason: impl Into<String>) -> Self {
        Self {
            step,
            mode: Mode::Predicted,
            reason: Some(reason.into()),
            tried: Vec::new(),
            chosen: None,
            seconds: 0.0,
        }
    }

    /// What plays was made by a repair.
    pub fn repaired(&self) -> bool {
        self.chosen
            .and_then(|i| self.tried.get(i))
            .is_some_and(|t| t.repair.is_some())
    }

    /// The measured scorecard of what plays.
    pub fn scorecard(&self) -> Option<&Scorecard> {
        self.chosen
            .and_then(|i| self.tried.get(i))
            .and_then(|t| t.rendered.as_ref())
            .map(|r| &r.scorecard)
    }

    /// The result the live session takes: `predicted` was the planner's pick.
    pub fn result(&self, predicted: &Step) -> dj_planner::AuditionResult {
        dj_planner::AuditionResult {
            predicted: predicted.transition.clone(),
            plays: self.step.transition.clone(),
            note: self.note(),
        }
    }

    /// The measurement of what plays, as a played transition's record keeps it (FB-05), for
    /// the transition starting at output time `start_s` of the set (the audition renders it
    /// at output times of its own).
    pub fn measured(&self, start_s: f64) -> Option<crate::MeasuredTransition> {
        let r = self
            .chosen
            .and_then(|i| self.tried.get(i))
            .and_then(|t| t.rendered.as_ref())?;
        Some(crate::MeasuredTransition {
            scorecard: r.scorecard.clone(),
            mix_momentary: r.mix_momentary.clone(),
            mix_start_s: r.mix_start_s - r.start_s + start_s,
        })
    }

    /// The compact note an audit or a record keeps.
    pub fn note(&self) -> AuditionNote {
        AuditionNote {
            mode: self.mode,
            reason: self.reason.clone(),
            renders: self.tried.iter().filter(|t| t.rendered.is_some()).count() as u32,
            repairs: self
                .chosen
                .map(|mut i| {
                    // The chain of repairs that led to what plays, oldest first.
                    let mut chain = Vec::new();
                    while let Some((r, from)) = self.tried.get(i).and_then(|t| t.repair) {
                        chain.push(r.name().to_owned());
                        i = from;
                    }
                    chain.reverse();
                    chain
                })
                .unwrap_or_default(),
            candidates: self
                .tried
                .iter()
                .map(|t| CandidateNote {
                    variant: t.step.transition.variant(),
                    repair: t.repair.map(|(r, _)| r.name().to_owned()),
                    failures: t
                        .rendered
                        .as_ref()
                        .map(|r| r.scorecard.failures.clone())
                        .unwrap_or_default(),
                    rendered: t.rendered.is_some(),
                    hole_lu: t.rendered.as_ref().map(|r| r.scorecard.hole_lu),
                    jump_db: t.rendered.as_ref().map(|r| r.scorecard.jump_db),
                })
                .collect(),
            chosen: self.chosen,
        }
    }
}

/// Limits on one audition.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Candidates at most.
    pub candidates: usize,
    /// Repair rounds per candidate.
    pub repair_rounds: usize,
    /// Renders at most.
    pub max_renders: usize,
    /// Stop starting renders after this instant (live only; `None` offline, where a set must
    /// come out the same every time).
    pub deadline: Option<Instant>,
    /// A skip's window (seconds of the outgoing song, TX-12): the candidates are the options
    /// inside it ([`Planner::skip_audition_candidates`]). `None` for a planned transition.
    pub window: Option<(f64, f64)>,
}

impl Limits {
    /// The configured limits, without a deadline.
    pub fn of(config: &Config) -> Self {
        let a = &config.planner.audition;
        Self {
            candidates: a.candidates as usize,
            repair_rounds: a.repair_rounds as usize,
            max_renders: a.max_renders as usize,
            deadline: None,
            window: None,
        }
    }

    /// A skip's short form: its candidates and one repair round, all inside its `window`, and
    /// its deadline from `now` (no render starts after it).
    pub fn skip(config: &Config, now: Instant, window: (f64, f64)) -> Self {
        let a = &config.planner.audition;
        Self {
            candidates: a.skip_candidates as usize,
            repair_rounds: 1,
            max_renders: a.skip_candidates as usize + 1,
            deadline: Some(now + std::time::Duration::from_secs_f64(a.skip_deadline_s)),
            window: Some(window),
        }
    }
}

/// Renders and measures candidates. Keeps the last few songs' audio and curves, so a set's
/// auditions decode each song once.
pub struct Auditioner<'a> {
    config: &'a Config,
    analyses: &'a HashMap<TrackId, Arc<TrackAnalysis>>,
    vocal_lines: &'a HashMap<TrackId, Lines>,
    media: Vec<(TrackId, Arc<TrackBuffer>)>,
    own: Vec<(TrackId, Arc<Curves>)>,
    /// Loads the stems of the tracks in `with_stems` (TX-06); `None`: no stems are played.
    stems: Option<Box<StemLoader<'a>>>,
    with_stems: HashSet<TrackId>,
}

impl<'a> Auditioner<'a> {
    /// An auditioner for songs with these analyses and (where known) vocal lines.
    pub fn new(
        config: &'a Config,
        analyses: &'a HashMap<TrackId, Arc<TrackAnalysis>>,
        vocal_lines: &'a HashMap<TrackId, Lines>,
    ) -> Self {
        Self {
            config,
            analyses,
            vocal_lines,
            media: Vec::new(),
            own: Vec::new(),
            stems: None,
            with_stems: HashSet::new(),
        }
    }

    /// Plays the stems of `tracks` (those whose stems are ready), loaded by `loader` where a
    /// candidate's clips need them (TX-06): stem techniques are heard as they will play.
    #[must_use]
    pub fn with_stems(mut self, loader: Box<StemLoader<'a>>, tracks: HashSet<TrackId>) -> Self {
        self.stems = Some(loader);
        self.with_stems = tracks;
        self
    }

    fn track(
        &mut self,
        id: TrackId,
        load: &mut TrackLoader<'_>,
    ) -> Result<Arc<TrackBuffer>, EngineError> {
        if let Some((_, t)) = self.media.iter().find(|(k, _)| *k == id) {
            return Ok(Arc::clone(t));
        }
        let t = load(id)?;
        self.media.push((id, Arc::clone(&t)));
        if self.media.len() > KEEP_TRACKS {
            self.media.remove(0);
        }
        Ok(t)
    }

    /// A song's own curves, at its own time, without automation or trim (for its body).
    fn own_curves(
        &mut self,
        id: TrackId,
        load: &mut TrackLoader<'_>,
    ) -> Result<Arc<Curves>, AuditError> {
        if let Some((_, c)) = self.own.iter().find(|(k, _)| *k == id) {
            return Ok(Arc::clone(c));
        }
        let t = self.track(id, load)?;
        let mut m =
            Meter::new(self.config.engine.sample_rate_hz, 0.0, false).map_err(AuditError::Meter)?;
        m.push(&t.left, &t.right);
        let c = Arc::new(m.finish());
        self.own.push((id, Arc::clone(&c)));
        if self.own.len() > KEEP_TRACKS {
            self.own.remove(0);
        }
        Ok(c)
    }

    /// A song's body over what `clip` plays of it (its source span), moved by the clip's trim.
    fn body_of(
        &mut self,
        clip: &Clip,
        load: &mut TrackLoader<'_>,
    ) -> Result<(f32, f32), AuditError> {
        let own = self.own_curves(clip.media.track_id, load)?;
        let sr = f64::from(self.config.engine.sample_rate_hz);
        let (lo, hi) = clip
            .warp
            .anchors
            .iter()
            .flat_map(|a| [a.source_frame, a.leaves_from()])
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), f| {
                (lo.min(f), hi.max(f))
            });
        let r = own.range(lo / sr, hi / sr);
        let trim = clip.trim_db;
        let level = metrics::body_of(
            own.short_term.get(r.clone()).unwrap_or(&[]),
            own.momentary.get(r.clone()).unwrap_or(&[]),
        ) + trim;
        let bass = quantile(own.bass.get(r).unwrap_or(&[]), 0.7) + trim;
        Ok((level, bass))
    }

    /// Renders `candidate` after `plan` (the set so far: its last step is the transition into
    /// the outgoing song) and measures it. `None` when it does not compile.
    ///
    /// # Errors
    ///
    /// When a song cannot be loaded or the render fails.
    pub fn render(
        &mut self,
        planner: &Planner,
        plan: &SetPlan,
        candidate: &Step,
        load: &mut TrackLoader<'_>,
    ) -> Result<Option<Rendered>, AuditError> {
        let config = self.config;
        // The two songs' clips as the set plays them: with the transition into the outgoing
        // song when there was one (its entry, its pitch), and the candidate.
        let order = plan.order();
        let (mini, k) = match plan.steps.last() {
            Some(prev) => {
                let before = order[order.len() - 2];
                let first_start_s = if plan.steps.len() == 1 {
                    plan.first_start_s
                } else {
                    planner
                        .begin(Some(before))
                        .map_err(|e| AuditError::Inconsistent(e.to_string()))?
                        .first_start_s
                };
                (
                    SetPlan {
                        first: before,
                        first_start_s,
                        fade_in_s: 0.0,
                        steps: vec![prev.clone(), candidate.clone()],
                    },
                    1,
                )
            }
            None => (
                SetPlan {
                    steps: vec![candidate.clone()],
                    ..plan.clone()
                },
                0,
            ),
        };
        let Ok(compiled) = compile(planner, &mini, config) else {
            return Ok(None);
        };
        let Some(t) = compiled.transitions.get(k) else {
            return Ok(None);
        };
        // The transition's own outgoing and incoming clips (EN-02 names them).
        let role = |r: ClipRole| t.clips.iter().find(|(_, x)| *x == r).map(|(i, _)| *i);
        let (Some(ka), Some(kb)) = (role(ClipRole::Outgoing), role(ClipRole::Incoming)) else {
            return Ok(None);
        };
        let (Some(ca), Some(cb)) = (
            compiled.timeline.clips.get(ka),
            compiled.timeline.clips.get(kb),
        ) else {
            return Ok(None);
        };
        let (scorecard, digest, mix) = self.measure(&compiled.timeline, t, (ca, cb), load)?;
        Ok(Some(Rendered {
            predicted: t.predicted,
            scorecard,
            digest,
            mix_start_s: mix.start_s,
            mix_momentary: mix.momentary,
            start_s: t.start_s,
        }))
    }

    fn measure(
        &mut self,
        timeline: &dj_core::timeline::Timeline,
        t: &PlacedTransition,
        (ca, cb): (&Clip, &Clip),
        load: &mut TrackLoader<'_>,
    ) -> Result<(Scorecard, u64, Curves), AuditError> {
        // Every clip the transition has (EN-02 adds clips of either song: a tease, an
        // acapella, a loop): each song's own signal is the sum of its decks.
        let clips: Vec<usize> = t.clips.iter().map(|(i, _)| *i).collect();
        let config = self.config;
        let sr_u = config.engine.sample_rate_hz;
        let sr = f64::from(sr_u);
        // What the scorecard reads: S2 compares the mix with each song's own rises over as long
        // again before and after it; S3 and S4 read 8 s either side.
        let end = t.end_s.max(t.outgoing_end_s);
        let span = (end + 2.0) - (t.start_s - 1.0);
        let pre = (1.0 + span).max(8.0) + WARM_UP_S;
        let post = (2.0 + span).max(8.0) + 0.5;
        let from_s = (t.start_s - pre).max(0.0);
        let to_s = end + post;
        let from = (from_s * sr).round() as u64;
        let frames = ((to_s - from_s) * sr).round().max(0.0) as usize;
        let (body_a, bass_a) = self.body_of(ca, load)?;
        let (body_b, bass_b) = self.body_of(cb, load)?;
        let a_id = ca.media.track_id;
        let b_id = cb.media.track_id;
        let deck_of = |id: TrackId| -> Vec<u8> {
            clips
                .iter()
                .filter_map(|&i| timeline.clips.get(i))
                .filter(|c| c.media.track_id == id)
                .map(|c| c.deck)
                .collect()
        };
        let (decks_a, decks_b) = (deck_of(a_id), deck_of(b_id));
        let start = from as f64 / sr;
        let mut mix_meter = Meter::new(sr_u, start, false).map_err(AuditError::Meter)?;
        let mut a_meter = Meter::new(sr_u, start, true).map_err(AuditError::Meter)?;
        let mut b_meter = Meter::new(sr_u, start, true).map_err(AuditError::Meter)?;
        let mut seams = SeamTaps::new(
            timeline,
            config.engine.stretch.jump_crossfade_ms,
            Some(&clips),
        );
        let range = RenderRange {
            from,
            frames,
            limiter: true,
            clips: Some(clips.clone()),
            riser: true,
        };
        // The two songs' audio, kept between renders.
        let (a_buf, b_buf) = (self.track(a_id, load)?, self.track(b_id, load)?);
        let mut cached = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            if id == a_id {
                Ok(Arc::clone(&a_buf))
            } else if id == b_id {
                Ok(Arc::clone(&b_buf))
            } else {
                Err(EngineError::Load(format!(
                    "track {id} is not in the audition"
                )))
            }
        };
        let mut position = from;
        let mut digest: u64 = 0xcbf2_9ce4_8422_2325;
        let mut sink = |l: &[f32], r: &[f32]| -> Result<(), EngineError> {
            for (x, y) in l.iter().zip(r) {
                for v in [x.to_bits(), y.to_bits()] {
                    digest = (digest ^ u64::from(v)).wrapping_mul(0x0100_0000_01b3);
                }
            }
            mix_meter.push(l, r);
            seams.push(position, l, r);
            position += l.len() as u64;
            Ok(())
        };
        let last_deck = config.engine.decks.saturating_sub(1);
        let (mut sum_a, mut sum_b) = ((Vec::new(), Vec::new()), (Vec::new(), Vec::new()));
        let mut decks = |deck: u8, l: &[f32], r: &[f32]| -> Result<(), EngineError> {
            for (decks, sum) in [(&decks_a, &mut sum_a), (&decks_b, &mut sum_b)] {
                if sum.0.len() != l.len() {
                    sum.0.clear();
                    sum.1.clear();
                    sum.0.resize(l.len(), 0.0f32);
                    sum.1.resize(l.len(), 0.0f32);
                }
                if decks.contains(&deck) {
                    for (s, x) in sum.0.iter_mut().zip(l) {
                        *s += x;
                    }
                    for (s, x) in sum.1.iter_mut().zip(r) {
                        *s += x;
                    }
                }
            }
            if deck == last_deck {
                a_meter.push(&sum_a.0, &sum_a.1);
                b_meter.push(&sum_b.0, &sum_b.1);
                for v in [&mut sum_a.0, &mut sum_a.1, &mut sum_b.0, &mut sum_b.1] {
                    v.iter_mut().for_each(|x| *x = 0.0);
                }
            }
            Ok(())
        };
        let with_stems = &self.with_stems;
        let stems_played = (
            self.stems.is_some() && with_stems.contains(&a_id),
            self.stems.is_some() && with_stems.contains(&b_id),
        );
        match self.stems.as_deref_mut() {
            Some(loader) => {
                let mut only =
                    |id: TrackId,
                     track: &TrackBuffer,
                     spans: &[(u64, u64)]|
                     -> Result<Option<dj_engine::StemBuffers>, EngineError> {
                        if with_stems.contains(&id) {
                            loader(id, track, spans)
                        } else {
                            Ok(None)
                        }
                    };
                render_range_tapped_with_stems(
                    &config.engine,
                    timeline,
                    &range,
                    &mut cached,
                    &mut only,
                    &mut sink,
                    &mut decks,
                )?;
            }
            None => render_range_tapped(
                &config.engine,
                timeline,
                &range,
                &mut cached,
                &mut sink,
                &mut decks,
            )?,
        }
        let mix = mix_meter.finish();
        let (curves_a, curves_b) = (a_meter.finish(), b_meter.finish());
        let seam_rises = seams.rises(&clips, t.start_s, end);
        let teases: Vec<&Clip> = t
            .clips
            .iter()
            .filter(|(_, r)| *r == ClipRole::Tease)
            .filter_map(|(k, _)| timeline.clips.get(*k))
            .collect();
        let sc = scorecard(
            config,
            t,
            (ca, cb),
            &teases,
            (self.analyses.get(&t.from), self.analyses.get(&t.to)),
            (self.vocal_lines.get(&t.from), self.vocal_lines.get(&t.to)),
            &mix,
            (&curves_a, &curves_b),
            seam_rises,
            Some(Bodies {
                a: body_a,
                b: body_b,
                bass_a,
                bass_b,
            }),
            &Gates::default(),
            stems_played,
        );
        Ok((sc, digest, mix))
    }

    /// Auditions the next transition: `chosen` (the planner's pick by prediction from `state`,
    /// after `plan`) and the planner's next candidates into the same song, each rendered and
    /// measured until one meets every gate; a candidate that fails is repaired (at most
    /// `limits.repair_rounds` rounds) before the next is tried. The planner chooses from what
    /// was measured.
    ///
    /// # Errors
    ///
    /// When the planner does not know the songs. A song that cannot be loaded or rendered makes
    /// the outcome predicted, not an error.
    pub fn audition(
        &mut self,
        planner: &Planner,
        plan: &SetPlan,
        state: &SetState,
        chosen: &Step,
        limits: Limits,
        load: &mut TrackLoader<'_>,
    ) -> Result<Outcome, AuditError> {
        let started = Instant::now();
        let plan_err = |e: dj_planner::PlanError| AuditError::Inconsistent(e.to_string());
        let k = limits.candidates.max(1);
        let candidates = match limits.window {
            Some(window) => planner.skip_audition_candidates(state, chosen, k, window),
            None => planner.audition_candidates(state, chosen, k),
        }
        .map_err(plan_err)?;
        let mut tried: Vec<Tried> = Vec::new();
        let mut renders = 0usize;
        let out_of_time = |renders: usize| {
            renders >= limits.max_renders || limits.deadline.is_some_and(|d| Instant::now() >= d)
        };
        let mut failure: Option<String> = None;
        'candidates: for cand in candidates {
            if out_of_time(renders) {
                break;
            }
            let rendered = match self.render(planner, plan, &cand, load) {
                Ok(r) => r,
                Err(e) => {
                    failure = Some(e.to_string());
                    break;
                }
            };
            renders += usize::from(rendered.is_some());
            tried.push(Tried {
                step: cand,
                rendered,
                repair: None,
            });
            let mut at = tried.len() - 1;
            for _ in 0..limits.repair_rounds {
                let Some(v) = tried[at].verdict() else {
                    break;
                };
                if v.passed() {
                    break 'candidates;
                }
                if out_of_time(renders) {
                    break 'candidates;
                }
                let specs: Vec<_> = tried.iter().map(|t| t.step.transition.clone()).collect();
                // A skip's repairs are drawn from inside its window (TX-12).
                let repairs = match limits.window {
                    Some(w) => planner.skip_repairs(state, &tried[at].step, &v.faults, &specs, w),
                    None => planner.repairs(state, &tried[at].step, &v.faults, &specs),
                }
                .map_err(plan_err)?;
                let Some((repair, step)) = repairs.into_iter().next() else {
                    break;
                };
                let rendered = match self.render(planner, plan, &step, load) {
                    Ok(r) => r,
                    Err(e) => {
                        failure = Some(e.to_string());
                        break 'candidates;
                    }
                };
                renders += usize::from(rendered.is_some());
                tried.push(Tried {
                    step,
                    rendered,
                    repair: Some((repair, at)),
                });
                at = tried.len() - 1;
            }
            if tried[at].verdict().is_some_and(|v| v.passed()) {
                break;
            }
        }
        let seconds = started.elapsed().as_secs_f64();
        if renders == 0 {
            let mut o = Outcome::predicted(
                chosen.clone(),
                failure.unwrap_or_else(|| "no candidate could be rendered".into()),
            );
            o.tried = tried;
            o.seconds = seconds;
            return Ok(o);
        }
        let results: Vec<(Step, Option<Verdict>)> = tried
            .iter()
            .map(|t| (t.step.clone(), t.verdict()))
            .collect();
        let pick = Planner::choose_auditioned(&results).unwrap_or(0);
        Ok(Outcome {
            step: tried[pick].step.clone(),
            mode: Mode::Auditioned,
            reason: None,
            tried,
            chosen: Some(pick),
            seconds,
        })
    }
}

/// Plans a set through every song as [`Planner::plan_set`] does (no requests), auditioning
/// each transition before the next is planned (TX-04): what an audit and `dj render --auto`
/// play, so offline sets match live ones. Returns the plan and each transition's outcome.
///
/// # Errors
///
/// When planning fails.
pub fn plan_set(
    planner: &Planner,
    first: Option<TrackId>,
    auditioner: &mut Auditioner<'_>,
    load: &mut TrackLoader<'_>,
) -> Result<(SetPlan, Vec<Outcome>), AuditError> {
    let plan_err = |e: dj_planner::PlanError| AuditError::Inconsistent(e.to_string());
    let config = auditioner.config;
    let mut plan = planner.begin(first).map_err(plan_err)?;
    let mut state = SetState {
        history: vec![plan.first],
        current_pitch: 0,
        current_free_from_s: plan.first_start_s,
        set_length: planner.len(),
        recent: Vec::new(),
        seed: dj_planner::seed_of(plan.first),
    };
    let mut outcomes = Vec::new();
    while state.history.len() < planner.len() {
        let Some(step) = planner.next(&state) else {
            break;
        };
        let outcome = if config.planner.audition.enabled {
            auditioner.audition(planner, &plan, &state, &step, Limits::of(config), load)?
        } else {
            Outcome::predicted(step, "audition is off")
        };
        let step = outcome.step.clone();
        state.history.push(step.track);
        state.current_pitch = step.transition.pitch_shift_semitones;
        state.current_free_from_s = step.free_from_s;
        dj_planner::remember(&mut state.recent, &step.transition, &config.planner.variety);
        plan.steps.push(step);
        outcomes.push(outcome);
    }
    Ok((plan, outcomes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_the_scorecard_names_is_a_fault() {
        let sc = Scorecard {
            failures: vec![
                "hole 3.4 LU (gate 3.0)".into(),
                "jump 5.0 dB (gate 4.0)".into(),
                "exit below body 5.0 LU (gate 4.0)".into(),
                "entry below body 5.0 LU (gate 4.0)".into(),
                "bass clash 2.0 beats (gate 1.0)".into(),
                "beat offset (median) 13.0 ms (gate 12.0)".into(),
                "beat offset (worst bar) 30.0 ms (gate 25.0)".into(),
                "downbeats do not line up".into(),
                "key clash 3.0 s (gate 2.0)".into(),
                "exit or entry off the phrase".into(),
                "vocal clash 1.0 bars (gate 0.5)".into(),
                "vocal cut mid-line".into(),
                "moment does not land".into(),
                "seam 7.0 dB (gate 6.0)".into(),
                "stretch 9.0 % (gate 8.0 %)".into(),
                "pitch 3.0 semitones".into(),
            ],
            ..Scorecard::default()
        };
        let f = faults(&sc);
        assert_eq!(f.len(), 14, "{f:?}");
        assert!(faults(&Scorecard::default()).is_empty());
    }
}

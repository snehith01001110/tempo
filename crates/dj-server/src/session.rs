//! The live session: what has played, what is planned, operator commands, and the timeline the
//! engine should be playing.
//!
//! Deterministic: driven by the engine's rendered position (`now`, in output samples), never by
//! a wall clock. Steps whose transition starts before `now + lead` are committed; everything
//! after is replanned on every event and the whole set is recompiled, so the committed past
//! always compiles to the same audio.

use std::collections::{BTreeSet, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::Timeline;
use dj_core::transition::TemplateKind;
use dj_core::transition::TransitionSpec;
use dj_planner::{
    AuditionNote, Compiled, CutShort, PlanError, PlanTrack, Planner, SetPlan, SetState, Shortlist,
    Step, compile,
};

use crate::record::{
    BuildInfo, Candidate, Cause, Predicted, RecordContext, Situation, TransitionRecord, recipe,
    transition_id,
};

/// How far ahead of the rendered position changes may take effect, in seconds. Covers the
/// render look-ahead and the control loop's own latency.
const LEAD_S: f64 = 0.5;

/// Audition notes kept for transitions that have not been recorded yet (TX-04): more than the
/// plan ever holds ahead.
const SETTLED_KEPT: usize = 32;
/// Planned transitions kept beyond the committed ones; one fewer when the songs would not fit
/// the memory budget for decoded audio (`engine.memory.mixes_mb`, PF-04).
const PLAN_AHEAD: usize = 2;
/// Bytes one second of a track takes as the engine holds it, per engine sample (stereo f32).
const BYTES_PER_FRAME: f64 = 8.0;
/// Clips stay in the engine's timeline this long after their audio ends (effect tails).
const KEEP_BEHIND_S: f64 = 12.0;
/// A resumed set fades in over this long.
const RESUME_FADE_S: f64 = 2.0;
/// The request id the dead-air guard skips with.
const DEAD_AIR_CALLER: &str = "dead-air-guard";
/// Who changes the pool of tracks (PF-03).
pub const LIBRARY_CALLER: &str = "library";

/// How many kinds of error a session remembers the cause of (the count is never capped).
pub const ERROR_CAUSES_MAX: usize = 32;
/// Snapshot format version.
const SNAPSHOT_VERSION: u32 = 1;

/// What a restart needs to resume the set: the track that was sounding and where, what had
/// played, and the operator's pending requests.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Format version.
    pub version: u32,
    /// Output time of the snapshot in the old process, in seconds.
    pub at_s: f64,
    /// The track sounding (the incoming one once its audio has started).
    pub current: TrackId,
    /// Its position, in seconds of its audio.
    pub position_s: f64,
    /// Tracks played before it, oldest first.
    pub history: Vec<TrackId>,
    /// Tracks forced to come next, in order.
    pub queue: Vec<TrackId>,
    /// `play_soon` deadlines: the track must come within this many tracks after `current`.
    pub deadlines: Vec<(TrackId, u32)>,
    /// Vetoed tracks and for how many more tracks after `current` (HU-06).
    #[serde(default)]
    pub vetoes: Vec<(TrackId, u32)>,
    /// A technique the host asked for the next transition into this track (HU-06).
    #[serde(default)]
    pub forced: Option<(TrackId, TemplateKind)>,
    /// Tracks in `queue` the host took from the shortlist (HU-06).
    #[serde(default)]
    pub taken: Vec<TrackId>,
    /// Tracks in `queue` that someone asked for (the rest are bridges the planner chose).
    /// Absent in snapshots written before it existed.
    #[serde(default)]
    pub requested: Vec<TrackId>,
    /// The style the set played at (TX-10); absent in snapshots written before it existed,
    /// which resume at the configured style.
    #[serde(default)]
    pub style: Option<f64>,
}

/// What an operator (or, later, a guest) asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "args", rename_all = "snake_case")]
pub enum CommandKind {
    /// This track is the very next one mixed in.
    PlayNext(TrackId),
    /// Reach this track within `within` tracks (default from config).
    PlaySoon {
        /// The requested track.
        track: TrackId,
        /// Deadline in tracks.
        within: Option<u32>,
    },
    /// Leave the current track early (or finish a running transition early).
    Skip,
    /// Report the state without changing it.
    Status,
    /// The host takes this song from the shortlist: it is the next one mixed in (HU-06).
    Take(TrackId),
    /// Not this song (default: the planned next one): left out of the DJ's own choices for a
    /// while (HU-06).
    Veto(Option<TrackId>),
    /// The next transition uses this technique, if the pair allows it (HU-06).
    Technique(TemplateKind),
    /// These tracks' stems were separated and stored while the set played (ST-04): the
    /// planner may use them from the next replan. Written to the command log like any
    /// command, so replaying the log gives the same set (arrival is an input, not a race).
    StemsReady(Vec<TrackId>),
    /// These tracks' stems were deleted to keep the stem store under its cap (ST-04): the
    /// planner stops using them from the next replan.
    StemsGone(Vec<TrackId>),
    /// Entries of the mashup map, computed in the background as stems arrive (TX-07): the
    /// planner may play their passages from the next replan. Logged like any command, so a
    /// replay plans with the same map.
    MashupFits(Vec<dj_core::mashup::MashupFit>),
    /// An audition settled the next transition (TX-04, ADR 0034): what the prediction chose,
    /// what plays instead, and what the audition did. Sent by the engine, never by a client,
    /// and logged like any command, so a replay of the log plays what was auditioned whatever
    /// the timing was. Applied only while the transition it settles is still the next one
    /// and not committed.
    Auditioned(Box<dj_planner::AuditionResult>),
    /// Play at this style from the next replan on (TX-10, `POST /v1/style`): 0 regular to 1
    /// funky. Logged like any command, so a replay plays each transition at the style it had.
    Style(StyleValue),
    /// The set's pool of tracks changed (PF-03): `added` finished analysis (or came back),
    /// `removed` left the folder. Sent by the engine, never by a client, and logged like any
    /// command, so a replay of the log sees the pool grow at the same moments. The first such
    /// entry of a set names the pool it started with.
    Library {
        /// Tracks that joined the pool.
        added: Vec<TrackId>,
        /// Tracks that left it.
        removed: Vec<TrackId>,
    },
}

/// A style value, 0 (regular) to 1 (funky) (TX-10, ADR 0036). Never NaN (commands with one
/// are refused before they reach a session), so equality is total.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct StyleValue(pub f64);

impl Eq for StyleValue {}

/// A command with its provenance (ADR 0015).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// Who sent it.
    pub caller: String,
    /// Caller-chosen id, echoed in the acknowledgement.
    pub request_id: String,
    /// Commands with the same key are applied once; repeats get the first acknowledgement.
    pub idempotency_key: Option<String>,
    /// What is asked.
    pub kind: CommandKind,
}

/// The answer to a command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ack {
    /// Echo of the request id.
    pub request_id: String,
    /// Whether the command was applied.
    pub accepted: bool,
    /// Output time (seconds) at which the command audibly takes effect, if it does.
    pub effective_at_s: Option<f64>,
    /// Human-readable detail.
    pub message: String,
}

/// One entry of the command log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    /// Output position when the command arrived, in seconds.
    pub at_s: f64,
    /// The command.
    pub command: Command,
    /// The acknowledgement given.
    pub ack: Ack,
}

/// A snapshot for operators.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionStatus {
    /// The style the set plays at, 0 (regular) to 1 (funky) (TX-10).
    pub style: f64,
    /// Output position, in seconds.
    pub now_s: f64,
    /// The track playing (the incoming one once a transition has started).
    pub current: TrackId,
    /// The transition in progress: template, from, to, when the outgoing track is out.
    pub transition: Option<(TemplateKind, TrackId, TrackId, f64)>,
    /// Upcoming transitions: template, track, start time.
    pub upcoming: Vec<(TemplateKind, TrackId, f64)>,
    /// Timeline revision.
    pub revision: u64,
    /// Plans that failed to compile and were not applied (planner bugs).
    pub errors: u64,
    /// Where the current track is, in seconds of its audio; `None` while its audio has not
    /// started yet (a transition into it has begun with a tempo ramp or an echo build).
    pub position_s: Option<f64>,
    /// Pending requests in the order they will play: the track, and for `play_soon` how many
    /// tracks it may still take (`None` for `play_next`). Bridge tracks are not listed.
    pub requests: Vec<(TrackId, Option<u32>)>,
    /// A skip waiting to start (ADR 0026): its transition (template, into, start, when the
    /// outgoing track is out), and whether it was already made sooner.
    pub pending_skip: Option<(TemplateKind, TrackId, f64, f64, bool)>,
    /// Seconds of the current track's audio per output second now (1 at its own speed).
    pub rate: Option<f64>,
}

/// The session.
pub struct Session {
    planner: Planner,
    /// Tracks played before the plan's first track (a resumed session).
    prior: Vec<TrackId>,
    config: Config,
    sr: f64,
    lead: u64,
    plan: SetPlan,
    compiled: Compiled,
    revision: u64,
    /// Tracks that must come next, in order (play_next, play_soon routes).
    queue: Vec<TrackId>,
    /// `play_soon` deadlines: the track must be at this index of the play order or earlier.
    deadlines: Vec<(TrackId, usize)>,
    /// A skip transition waiting to start (with its window); kept through replans.
    pinned: Option<(Step, (f64, f64))>,
    /// The pending skip was already moved sooner by a second `skip`: a third does nothing new.
    skip_sooner: bool,
    /// The pending skip came from the dead-air guard, not the host.
    pinned_dead_air: bool,
    /// Vetoed tracks and the play-order index (counting `prior`) from which they may be chosen
    /// again.
    vetoes: Vec<(TrackId, usize)>,
    /// A technique forced for the next transition into this track.
    forced: Option<(TrackId, TemplateKind)>,
    /// Queued tracks the host took from the shortlist (their transitions are nudges).
    taken: Vec<TrackId>,
    /// At the last take or veto: the DJ's own pick then, and the taken song's rank.
    last_steer: Option<(TrackId, Option<usize>)>,
    /// Why each step of the plan happens, parallel to `plan.steps`.
    causes: Vec<Cause>,
    /// The songs compared for each step the DJ chose itself, parallel to `plan.steps`.
    shortlists: Vec<Option<Shortlist>>,
    /// For each skip step, the window it had to leave in, parallel to `plan.steps`.
    windows: Vec<Option<(f64, f64)>>,
    /// Tracks someone asked for that have not been committed yet. `queue` also holds bridge
    /// tracks the planner routed in; those are not here.
    requested: Vec<TrackId>,
    log: Vec<LogEntry>,
    idempotent: HashMap<String, Ack>,
    errors: u64,
    /// What each counted error was, with how often, in the order first seen (at most
    /// [`ERROR_CAUSES_MAX`] kinds).
    error_causes: Vec<(String, u64)>,
    dirty: bool,
    /// Tracks whose files left the folder (PF-03): never chosen, until they come back.
    gone: BTreeSet<TrackId>,
    /// Tracks whose files could not be read ([`Session::mark_unavailable`]).
    unavailable: BTreeSet<TrackId>,
    /// From which position of the play order (counting `prior`) the pool had how many tracks:
    /// a track may not repeat within half the pool it was chosen from (PF-03).
    pool_sizes: Vec<(usize, usize)>,
    /// Pool changes so far (for their request ids).
    pool_changes: u64,
    /// The last replan planned one song ahead instead of [`PLAN_AHEAD`]: the songs would not
    /// have fit `engine.memory.mixes_mb` (PF-04).
    short_of_memory: bool,
    /// Auditions that settled a transition (TX-04): the prediction's pick, what plays instead,
    /// and the note. A replan that chooses the same pick plays what was auditioned.
    auditions: Vec<(TransitionSpec, Step)>,
    /// What plays after each audition, and its note, newest last (at most
    /// [`SETTLED_KEPT`]): a step whose transition is here was settled by audition.
    settled: Vec<(TransitionSpec, AuditionNote)>,
}

impl Session {
    /// Starts a session opening with `first` (or the planner's choice).
    pub fn new(
        planner: Planner,
        config: &Config,
        first: Option<TrackId>,
    ) -> Result<Self, PlanError> {
        let sr = f64::from(config.engine.sample_rate_hz);
        let opening = planner.begin(first)?;
        let compiled = compile(&planner, &opening, config)?;
        let mut session = Self {
            planner,
            prior: Vec::new(),
            config: config.clone(),
            sr,
            lead: (LEAD_S * sr) as u64,
            plan: opening,
            compiled,
            revision: 0,
            queue: Vec::new(),
            deadlines: Vec::new(),
            pinned: None,
            skip_sooner: false,
            pinned_dead_air: false,
            vetoes: Vec::new(),
            forced: None,
            taken: Vec::new(),
            last_steer: None,
            causes: Vec::new(),
            shortlists: Vec::new(),
            windows: Vec::new(),
            requested: Vec::new(),
            log: Vec::new(),
            idempotent: HashMap::new(),
            errors: 0,
            error_causes: Vec::new(),
            dirty: true,
            gone: BTreeSet::new(),
            unavailable: BTreeSet::new(),
            pool_sizes: Vec::new(),
            pool_changes: 0,
            short_of_memory: false,
            auditions: Vec::new(),
            settled: Vec::new(),
        };
        session.pool_sizes.push((0, session.pool_len()));
        session.replan(0);
        Ok(session)
    }

    /// The planned set (committed and planned steps).
    pub fn plan(&self) -> &SetPlan {
        &self.plan
    }

    /// The compiled set.
    pub fn compiled(&self) -> &Compiled {
        &self.compiled
    }

    /// The command log.
    pub fn log(&self) -> &[LogEntry] {
        &self.log
    }

    fn s(&self, samples: u64) -> f64 {
        samples as f64 / self.sr
    }

    /// Number of steps whose transition has started (or starts within the lead).
    fn committed(&self, now: u64) -> usize {
        let horizon = self.s(now + self.lead);
        self.compiled
            .transitions
            .iter()
            .take_while(|t| t.start_s <= horizon)
            .count()
    }

    /// Replans everything after the committed steps and recompiles. Keeps the old plan if the
    /// new one does not compile (audio first).
    fn replan(&mut self, now: u64) {
        let fixed = self.committed(now);
        let mut steps: Vec<Step> = self.plan.steps[..fixed].to_vec();
        let mut causes: Vec<Cause> = (0..fixed).map(|i| self.cause(i)).collect();
        let mut shortlists: Vec<Option<Shortlist>> =
            (0..fixed).map(|i| self.shortlist(i).cloned()).collect();
        let mut windows: Vec<Option<(f64, f64)>> = (0..fixed)
            .map(|i| self.windows.get(i).copied().flatten())
            .collect();
        let pinned_window = self.pinned.as_ref().map(|(_, w)| *w);
        // Requests are kept until their track is committed.
        let done: BTreeSet<TrackId> = std::iter::once(self.plan.first)
            .chain(steps.iter().map(|s| s.track))
            .collect();
        self.queue.retain(|t| !done.contains(t));
        self.deadlines.retain(|(t, _)| !done.contains(t));
        self.requested.retain(|t| !done.contains(t));
        self.taken.retain(|t| !done.contains(t));
        if self.forced.is_some_and(|(t, _)| done.contains(&t)) {
            self.forced = None;
        }
        // Vetoes hold for the DJ's own choices until their song count runs out.
        let next_index = self.prior.len() + fixed + 1;
        self.vetoes.retain(|(_, until)| *until > next_index);
        let avoided: Vec<TrackId> = self.vetoes.iter().map(|(t, _)| *t).collect();
        self.planner.set_avoided(&avoided);
        let mut queue = self.queue.clone();
        // A pinned skip that has started is history; one that no longer starts from the
        // current track is stale.
        let current = steps.last().map_or(self.plan.first, |s| s.track);
        if let Some((p, _)) = &self.pinned
            && (steps.iter().any(|s| s.transition == p.transition)
                || p.transition.outgoing != current)
        {
            // A stale skip's song, when it was asked for, goes back to the head of the queue
            // (the skip took it from there): the request outlives the skip (TX-12).
            let back = p.track;
            if !done.contains(&back)
                && self.requested.contains(&back)
                && !self.queue.contains(&back)
            {
                self.queue.insert(0, back);
                queue.insert(0, back);
            }
            self.pinned = None;
            self.skip_sooner = false;
        }
        let mut pinned = self.pinned.as_ref().map(|(p, _)| p.clone());
        let mut candidate = self.plan.clone();
        self.short_of_memory = false;
        while steps.len() < fixed + PLAN_AHEAD {
            candidate.steps = steps.clone();
            let state = self.state_from(&candidate);
            let mut shortlist = None;
            let mut window = None;
            let (step, cause) = if let Some(p) = pinned.take() {
                window = pinned_window;
                let cause = if self.pinned_dead_air {
                    Cause::DeadAir
                } else if self.skip_sooner {
                    Cause::Sooner
                } else {
                    Cause::Skip
                };
                (Some(p), cause)
            } else if let Some(next) = queue.first().copied() {
                queue.remove(0);
                if state.history.contains(&next) {
                    continue;
                }
                let cause = if self.taken.contains(&next) {
                    Cause::Nudge
                } else if self.requested.contains(&next) {
                    Cause::Request
                } else {
                    Cause::Planned
                };
                (self.planner.transition(&state, next, false).ok(), cause)
            } else {
                // Every track not played yet may be unfit to come next (too short, or the pool
                // is small because it is still growing, PF-03): then a track played more than
                // half a pool ago may come back, rather than the set running dry.
                let traced = self.planner.next_traced(&state).or_else(|| {
                    let keep = (self.pool_len() / 2).max(1);
                    (state.history.len() > keep)
                        .then(|| {
                            let mut short = state.clone();
                            short.history = state.history[state.history.len() - keep..].to_vec();
                            self.planner.next_traced(&short)
                        })
                        .flatten()
                });
                match traced {
                    Some((step, list)) => {
                        shortlist = Some(list);
                        (Some(step), Cause::Planned)
                    }
                    None => (None, Cause::Planned),
                }
            };
            // A technique the host asked for the next transition (HU-06).
            let (step, cause) = match (step, self.forced) {
                (Some(s), Some((to, template)))
                    if steps.len() == fixed
                        && s.track == to
                        && s.transition.template != template =>
                {
                    match self.planner.transition_with(&state, to, template) {
                        Ok(Some(forced)) => (Some(forced), Cause::Nudge),
                        _ => (Some(s), cause),
                    }
                }
                (Some(s), Some((to, _))) if steps.len() == fixed && s.track == to => {
                    (Some(s), Cause::Nudge)
                }
                (step, _) => (step, cause),
            };
            // What an audition settled for this pick plays instead (TX-04).
            let step =
                step.map(
                    |s| match self.auditions.iter().find(|(p, _)| *p == s.transition) {
                        Some((_, plays)) => plays.clone(),
                        None => s,
                    },
                );
            match step {
                // Past the first song ahead, a song is planned only if the songs the engine
                // then holds fit the budget: never fewer than one, and audio is never dropped.
                Some(s)
                    if steps.len() > fixed && !self.fits(&candidate.first, &steps, &s, fixed) =>
                {
                    self.short_of_memory = true;
                    break;
                }
                Some(s) => {
                    steps.push(s);
                    causes.push(cause);
                    shortlists.push(shortlist);
                    windows.push(window);
                }
                None => break,
            }
        }
        if let Some((to, _)) = self.forced
            && steps.get(fixed).is_some_and(|s| s.track != to)
        {
            self.forced = None;
        }
        candidate.steps = steps;
        match compile(&self.planner, &candidate, &self.config) {
            Ok(compiled) => {
                if compiled.timeline.clips != self.compiled.timeline.clips {
                    self.dirty = true;
                }
                self.plan = candidate;
                self.compiled = compiled;
                self.causes = causes;
                self.shortlists = shortlists;
                self.windows = windows;
            }
            Err(e) => self.error(&format!("the plan did not compile: {e}")),
        }
    }

    /// Whether the songs the engine holds once `next` is planned after `steps` fit the budget
    /// for decoded mixes: the song going out of the last started transition, the one coming
    /// in, and those planned after it (their lengths at the engine rate).
    fn fits(&self, first: &TrackId, steps: &[Step], next: &Step, fixed: usize) -> bool {
        let order: Vec<TrackId> = std::iter::once(*first)
            .chain(steps.iter().map(|s| s.track))
            .chain(std::iter::once(next.track))
            .collect();
        let from = fixed.saturating_sub(1);
        let seconds: f64 = order[from.min(order.len())..]
            .iter()
            .filter_map(|id| self.planner.track(*id))
            .map(|t| t.duration_s.max(0.0))
            .sum();
        let budget = f64::from(self.config.engine.memory.mixes_mb) * 1e6;
        seconds * self.sr * BYTES_PER_FRAME <= budget
    }

    /// Songs planned past the one coming in: two (`PLAN_AHEAD`), or one when the songs would not
    /// fit the memory budget for decoded audio (PF-04).
    pub fn plan_ahead(&self) -> usize {
        if self.short_of_memory { 1 } else { PLAN_AHEAD }
    }

    fn state_from(&self, plan: &SetPlan) -> SetState {
        let mut history = self.prior.clone();
        history.push(plan.first);
        history.extend(plan.steps.iter().map(|s| s.track));
        let (pitch, free) = match plan.steps.last() {
            Some(step) => (step.transition.pitch_shift_semitones, step.free_from_s),
            None => (0, plan.first_start_s),
        };
        // The pool, not every track the planner holds: tracks that left the folder or cannot be
        // read are not there to choose (PF-03).
        let len = self.pool_len().max(1);
        let history = if history.len() >= len {
            let keep = (len / 2).max(1);
            history.split_off(history.len() - keep)
        } else {
            history
        };
        SetState {
            history,
            current_pitch: pitch,
            current_free_from_s: free,
            set_length: len,
            recent: recent_before(plan, plan.steps.len(), self.planner.config()),
            seed: self.seed(plan),
        }
    }

    /// Takes the idempotency keys of commands already answered (the command log of earlier
    /// runs, ADR 0016): a client retrying a command across a restart gets its first
    /// acknowledgement again, and the command is not applied twice (GW-06). Pool changes carry
    /// no key.
    pub fn remember(&mut self, entries: &[LogEntry]) {
        for e in entries {
            if let Some(key) = &e.command.idempotency_key {
                self.idempotent
                    .entry(key.clone())
                    .or_insert_with(|| e.ack.clone());
            }
        }
    }

    /// The set's seed (TX-03): from the first track the session played.
    fn seed(&self, plan: &SetPlan) -> u64 {
        dj_planner::seed_of(self.prior.first().copied().unwrap_or(plan.first))
    }

    /// Handles a command arriving when the engine has rendered up to `now`.
    pub fn command(&mut self, command: Command, now: u64) -> Ack {
        if let Some(key) = &command.idempotency_key
            && let Some(ack) = self.idempotent.get(key)
        {
            let mut ack = ack.clone();
            ack.request_id = command.request_id.clone();
            return ack;
        }
        let ack = match &command.kind {
            CommandKind::PlayNext(t) => self.play_next(*t, now, &command.request_id),
            CommandKind::PlaySoon { track, within } => {
                let within =
                    within.unwrap_or(self.config.planner.requests.play_soon_default_within);
                self.play_soon(*track, within, now, &command.request_id)
            }
            CommandKind::Skip => self.skip(now, &command.request_id),
            CommandKind::Take(t) => self.take(*t, now, &command.request_id),
            CommandKind::Veto(t) => self.veto(*t, now, &command.request_id),
            CommandKind::Technique(template) => self.technique(*template, now, &command.request_id),
            CommandKind::StemsReady(ids) => self.stems(ids, true, now, &command.request_id),
            CommandKind::StemsGone(ids) => self.stems(ids, false, now, &command.request_id),
            CommandKind::MashupFits(fits) => {
                self.planner.add_mashups(fits);
                self.replan(now);
                Ack {
                    request_id: command.request_id.clone(),
                    accepted: true,
                    effective_at_s: None,
                    message: format!("{} mashup map entries", fits.len()),
                }
            }
            CommandKind::Auditioned(r) => self.auditioned(r, now, &command.request_id),
            CommandKind::Style(style) => self.style(style.0, now, &command.request_id),
            CommandKind::Library { .. } => Self::reject(
                &command.request_id,
                "the pool of tracks changes with the folder, not by command",
            ),
            CommandKind::Status => Ack {
                request_id: command.request_id.clone(),
                accepted: true,
                effective_at_s: None,
                message: format!("revision {}", self.revision),
            },
        };
        if let Some(key) = &command.idempotency_key {
            self.idempotent.insert(key.clone(), ack.clone());
        }
        self.log.push(LogEntry {
            at_s: self.s(now),
            command,
            ack: ack.clone(),
        });
        ack
    }

    fn reject(request_id: &str, message: impl Into<String>) -> Ack {
        Ack {
            request_id: request_id.to_owned(),
            accepted: false,
            effective_at_s: None,
            message: message.into(),
        }
    }

    fn accept(&self, request_id: &str, track: Option<TrackId>, message: &str) -> Ack {
        let at = track.and_then(|t| {
            self.compiled
                .transitions
                .iter()
                .find(|x| x.to == t)
                .map(|x| x.start_s)
        });
        Ack {
            request_id: request_id.to_owned(),
            accepted: true,
            effective_at_s: at,
            message: message.to_owned(),
        }
    }

    fn committed_tracks(&self, now: u64) -> BTreeSet<TrackId> {
        let fixed = self.committed(now);
        self.prior
            .iter()
            .copied()
            .chain(std::iter::once(self.plan.first))
            .chain(self.plan.steps[..fixed].iter().map(|s| s.track))
            .collect()
    }

    /// The style the set plays at, 0 (regular) to 1 (funky) (TX-10).
    pub fn style_value(&self) -> f64 {
        self.planner.style()
    }

    /// `style`: plays at it from the next replan on. Committed transitions keep the style
    /// they were planned at.
    fn style(&mut self, style: f64, now: u64, request_id: &str) -> Ack {
        if !(0.0..=1.0).contains(&style) {
            return Self::reject(request_id, "the style is a number from 0 to 1");
        }
        // Planners made later (the pool changes) start from the session's config.
        self.config.planner.variety.style = style;
        if !self.planner.set_style(style) {
            return Ack {
                request_id: request_id.to_owned(),
                accepted: true,
                effective_at_s: None,
                message: format!("style already {style:.2}"),
            };
        }
        self.replan(now);
        Ack {
            request_id: request_id.to_owned(),
            accepted: true,
            effective_at_s: None,
            message: format!("style {style:.2} from the next transition planned"),
        }
    }

    /// What a restart needs to resume from output position `now`.
    pub fn snapshot(&self, now: u64) -> Snapshot {
        let order = self.plan.order();
        let clips = &self.compiled.timeline.clips;
        // The latest clip whose audio is playing at `now` (clips are in play order).
        let (k, position_s) = (0..clips.len().min(order.len()))
            .rev()
            .find_map(|k| clips[k].warp.source_at(now).map(|src| (k, src / self.sr)))
            .unwrap_or((0, self.plan.first_start_s));
        let mut history = self.prior.clone();
        history.extend(order[..k].iter().copied());
        let deadlines = self
            .deadlines
            .iter()
            .filter(|(t, d)| *d > k && !order[..=k].contains(t))
            .map(|(t, d)| (*t, (d - k) as u32))
            .collect();
        Snapshot {
            version: SNAPSHOT_VERSION,
            at_s: self.s(now),
            current: order[k],
            position_s,
            history,
            queue: self.queue.clone(),
            deadlines,
            requested: self.requested.clone(),
            vetoes: {
                let here = self.prior.len() + k;
                self.vetoes
                    .iter()
                    .filter(|(_, until)| *until > here)
                    .map(|(t, until)| (*t, (until - here) as u32))
                    .collect()
            },
            forced: self.forced,
            taken: self.taken.clone(),
            style: Some(self.planner.style()),
        }
    }

    /// Resumes a set from `snapshot` in a new process: the sounding track fades in at its saved
    /// position, and history, queue and deadlines carry over.
    pub fn resume(
        planner: Planner,
        config: &Config,
        snapshot: &Snapshot,
    ) -> Result<Self, PlanError> {
        let sr = f64::from(config.engine.sample_rate_hz);
        // The style the set had (TX-10): this config and its planners play at it.
        let mut planner = planner;
        let mut config = config.clone();
        if let Some(style) = snapshot.style.filter(|s| s.is_finite()) {
            let style = style.clamp(0.0, 1.0);
            config.planner.variety.style = style;
            planner.set_style(style);
        }
        let config = &config;
        let opening = planner.begin_at(snapshot.current, snapshot.position_s, RESUME_FADE_S)?;
        let compiled = compile(&planner, &opening, config)?;
        let known: Vec<TrackId> = snapshot
            .queue
            .iter()
            .copied()
            .filter(|t| planner.contains(*t))
            .collect();
        let mut session = Self {
            planner,
            prior: snapshot.history.clone(),
            config: config.clone(),
            sr,
            lead: (LEAD_S * sr) as u64,
            plan: opening,
            compiled,
            revision: 0,
            queue: known.clone(),
            deadlines: snapshot
                .deadlines
                .iter()
                .map(|(t, n)| (*t, *n as usize))
                .collect(),
            pinned: None,
            skip_sooner: false,
            pinned_dead_air: false,
            vetoes: Vec::new(),
            forced: None,
            taken: Vec::new(),
            last_steer: None,
            causes: Vec::new(),
            shortlists: Vec::new(),
            windows: Vec::new(),
            requested: snapshot
                .requested
                .iter()
                .copied()
                .filter(|t| known.contains(t))
                .collect(),
            log: Vec::new(),
            idempotent: HashMap::new(),
            errors: 0,
            error_causes: Vec::new(),
            dirty: true,
            gone: BTreeSet::new(),
            unavailable: BTreeSet::new(),
            pool_sizes: Vec::new(),
            pool_changes: 0,
            short_of_memory: false,
            auditions: Vec::new(),
            settled: Vec::new(),
        };
        session.pool_sizes.push((0, session.pool_len()));
        let base = snapshot.history.len();
        session.vetoes = snapshot
            .vetoes
            .iter()
            .map(|(t, n)| (*t, base + *n as usize))
            .collect();
        session.forced = snapshot.forced;
        session.taken = snapshot
            .taken
            .iter()
            .copied()
            .filter(|t| known.contains(t))
            .collect();
        session.replan(0);
        Ok(session)
    }

    /// Counts an error and remembers what it was.
    fn error(&mut self, cause: &str) {
        self.errors += 1;
        if let Some(c) = self.error_causes.iter_mut().find(|(c, _)| c == cause) {
            c.1 += 1;
        } else if self.error_causes.len() < ERROR_CAUSES_MAX {
            self.error_causes.push((cause.to_owned(), 1));
        }
    }

    /// What the counted errors were (`errors` in the status), with how often each happened, in
    /// the order first seen; at most [`ERROR_CAUSES_MAX`] kinds.
    pub fn error_causes(&self) -> &[(String, u64)] {
        &self.error_causes
    }

    fn known(&self, t: TrackId) -> bool {
        self.planner.contains(t) && !self.planner.is_excluded(t)
    }

    /// `t` can no longer be played (its file went away while the set ran): it is never
    /// chosen again, requests for it are dropped, and everything not yet committed is
    /// replanned. Counted as a plan error. Returns false when `t` is the track now playing or
    /// already committed, which this cannot help (those are in memory already).
    pub fn mark_unavailable(&mut self, t: TrackId, now: u64) -> bool {
        if !self.planner.exclude(t) {
            return false;
        }
        self.unavailable.insert(t);
        self.error("a track became unavailable");
        self.forget_requests(t);
        self.pool_changed_at(now);
        // A replan rebuilds every uncommitted step, so the track drops out of the plan.
        let committed = self.committed_tracks(now).contains(&t);
        self.replan(now);
        !committed
    }

    /// Notes that the pool changed at `now`: every step not committed is chosen from the pool
    /// as it is now.
    fn pool_changed_at(&mut self, now: u64) {
        // A skip waiting to start keeps the track it was chosen with.
        let kept = usize::from(self.pinned.is_some());
        let from = self.prior.len() + 1 + self.committed(now) + kept;
        self.pool_sizes.retain(|(at, _)| *at < from);
        self.pool_sizes.push((from, self.pool_len()));
    }

    /// How many tracks the pool had when the track at `position` of the play order (counting
    /// `prior`) was chosen.
    fn pool_at(&self, position: usize) -> usize {
        self.pool_sizes
            .iter()
            .rev()
            .find(|(at, _)| *at <= position)
            .map_or_else(|| self.pool_len(), |(_, n)| *n)
    }

    /// Drops every request for `t`.
    fn forget_requests(&mut self, t: TrackId) {
        self.queue.retain(|q| *q != t);
        self.requested.retain(|q| *q != t);
        self.deadlines.retain(|(q, _)| *q != t);
        if self.pinned.as_ref().is_some_and(|(p, _)| p.track == t) {
            self.pinned = None;
            self.skip_sooner = false;
        }
    }

    /// The pool of tracks changed (PF-03): `added` finished analysis or came back to the
    /// folder, `removed` left it. `tracks` is every track the set may still need: the pool,
    /// and any track that left it (the playing one plays on from memory, and the committed
    /// past is compiled again on every replan). Everything not committed is replanned, so a
    /// new track can be chosen from the next transition on; a track that left is never chosen
    /// again, and requests for it are dropped. Logged like a command
    /// ([`CommandKind::Library`]); replaying the log with the same tracks gives the same set.
    pub fn library_changed(
        &mut self,
        tracks: Vec<PlanTrack>,
        added: Vec<TrackId>,
        removed: Vec<TrackId>,
        now: u64,
    ) -> Ack {
        self.pool_changes += 1;
        let request_id = format!("library-{}", self.pool_changes);
        let needed: BTreeSet<TrackId> = self
            .prior
            .iter()
            .copied()
            .chain(self.plan.order())
            .collect();
        let have: BTreeSet<TrackId> = tracks.iter().map(|t| t.id).collect();
        let ack = if let Some(missing) = needed.iter().find(|t| !have.contains(t)) {
            // Audio first: keep the pool the set has.
            Self::reject(
                &request_id,
                format!("the new pool leaves out {missing}, which the set still needs"),
            )
        } else {
            let mut planner = Planner::new(tracks, &self.config);
            // The map computed so far stays (TX-07).
            planner.add_mashups(&self.planner.mashups());
            for t in &added {
                self.gone.remove(t);
            }
            for t in &removed {
                self.gone.insert(*t);
            }
            for t in self.gone.iter().chain(&self.unavailable) {
                planner.exclude(*t);
            }
            self.planner = planner;
            for t in &removed {
                self.forget_requests(*t);
            }
            self.pool_changed_at(now);
            self.replan(now);
            let pool = self.pool_len();
            Ack {
                request_id: request_id.clone(),
                accepted: true,
                effective_at_s: None,
                message: format!(
                    "{} joined, {} left; {pool} tracks in the pool",
                    added.len(),
                    removed.len()
                ),
            }
        };
        self.log.push(LogEntry {
            at_s: self.s(now),
            command: Command {
                caller: LIBRARY_CALLER.into(),
                request_id,
                idempotency_key: None,
                kind: CommandKind::Library { added, removed },
            },
            ack: ack.clone(),
        });
        ack
    }

    /// Logs the pool the set starts with (the first [`CommandKind::Library`] entry), without
    /// changing anything: a replay starts from it.
    pub fn log_pool(&mut self, tracks: Vec<TrackId>) {
        let n = tracks.len();
        self.log.push(LogEntry {
            at_s: 0.0,
            command: Command {
                caller: LIBRARY_CALLER.into(),
                request_id: "library-0".into(),
                idempotency_key: None,
                kind: CommandKind::Library {
                    added: tracks,
                    removed: Vec::new(),
                },
            },
            ack: Ack {
                request_id: "library-0".into(),
                accepted: true,
                effective_at_s: None,
                message: format!("the set starts with {n} tracks"),
            },
        });
    }

    /// Tracks in the pool: the planner's, less those that left or cannot be read.
    pub fn pool_len(&self) -> usize {
        let out = self
            .gone
            .union(&self.unavailable)
            .filter(|t| self.planner.contains(**t))
            .count();
        self.planner.len().saturating_sub(out)
    }

    /// `ids` have stems from now on, or no longer (ST-04): everything not yet committed is
    /// replanned, so a committed transition never changes under the engine. Tracks the
    /// planner does not have, or whose answer does not change, are ignored.
    fn stems(&mut self, ids: &[TrackId], ready: bool, now: u64, request_id: &str) -> Ack {
        let mut changed = 0usize;
        for &id in ids {
            if self.planner.set_stems(id, ready) {
                changed += 1;
            }
        }
        if changed > 0 {
            self.replan(now);
        }
        Ack {
            request_id: request_id.to_owned(),
            accepted: true,
            effective_at_s: None,
            message: format!(
                "stems {} for {changed} tracks",
                if ready { "ready" } else { "gone" }
            ),
        }
    }

    /// What the DJ's own pick was, and where a taken song ranked in its shortlist, at the last
    /// take or veto (for the signal log).
    pub fn last_steer(&self) -> Option<(TrackId, Option<usize>)> {
        self.last_steer
    }

    /// Takes an audition's result (TX-04): when the transition it settles is still the next one
    /// and not committed, what it chose plays from the next replan.
    fn auditioned(&mut self, r: &dj_planner::AuditionResult, now: u64, request_id: &str) -> Ack {
        let fixed = self.committed(now);
        let Some(next) = self.plan.steps.get(fixed) else {
            return Self::reject(request_id, "no transition is planned");
        };
        if next.transition != r.predicted {
            return Self::reject(
                request_id,
                "the transition it settles is no longer the next one (late or replanned)",
            );
        }
        let plays = if r.plays == r.predicted {
            next.clone()
        } else {
            let mut so_far = self.plan.clone();
            so_far.steps.truncate(fixed);
            let state = self.state_from(&so_far);
            // A skip's audition chose among the options inside its window (TX-12).
            let found = match self.skip_window(&r.predicted) {
                Some(window) => self.planner.skip_step_with(&state, &r.plays, window),
                None => self.planner.step_with(&state, &r.plays),
            };
            match found {
                Some(s) => Step {
                    cut_short: next.cut_short,
                    ..s
                },
                None => {
                    return Self::reject(request_id, "what it chose is not an option of the pair");
                }
            }
        };
        // What it chose must still start after the commit point: an earlier exit may not.
        if plays.transition != next.transition {
            let mut candidate = self.plan.clone();
            candidate.steps.truncate(fixed);
            candidate.steps.push(plays.clone());
            let horizon = self.s(now + self.lead);
            match compile(&self.planner, &candidate, &self.config) {
                Ok(c)
                    if c.transitions
                        .get(fixed)
                        .is_some_and(|t| t.start_s > horizon) => {}
                _ => {
                    return Self::reject(
                        request_id,
                        "what it chose would start before the commit point",
                    );
                }
            }
        }
        let message = format!(
            "auditioned: {} plays{}",
            plays.transition.variant(),
            if r.note.repairs.is_empty() {
                String::new()
            } else {
                format!(" (repaired: {})", r.note.repairs.join(", "))
            }
        );
        self.settled
            .push((plays.transition.clone(), r.note.clone()));
        if self.settled.len() > SETTLED_KEPT {
            self.settled.remove(0);
        }
        // Kept (as many as the notes), not dropped once committed: a replan that picks the
        // same transition again must play what was auditioned, or it would be auditioned again.
        self.auditions.retain(|(p, _)| *p != r.predicted);
        self.auditions.push((r.predicted.clone(), plays));
        if self.auditions.len() > SETTLED_KEPT {
            self.auditions.remove(0);
        }
        self.replan(now);
        self.accept(request_id, None, &message)
    }

    /// The next transition an audition should settle (TX-04), when it has not been: its index,
    /// the set before it (its last step the transition into the outgoing song), the planner's
    /// state there, the step the prediction chose, and, for a skip, its window (seconds of the
    /// outgoing song; the audition's candidates lie inside it, TX-12).
    #[allow(clippy::type_complexity)]
    pub fn audition_job(
        &self,
        now: u64,
    ) -> Option<(usize, SetPlan, SetState, Step, Option<(f64, f64)>)> {
        let fixed = self.committed(now);
        let step = self.plan.steps.get(fixed)?;
        if self.settled.iter().any(|(t, _)| *t == step.transition)
            || self.auditions.iter().any(|(p, _)| *p == step.transition)
        {
            return None;
        }
        let mut so_far = self.plan.clone();
        so_far.steps.truncate(fixed);
        let state = self.state_from(&so_far);
        let skip = self.skip_window(&step.transition);
        Some((fixed, so_far, state, step.clone(), skip))
    }

    /// The window of the pending skip whose transition is `spec`, if it is one.
    fn skip_window(&self, spec: &TransitionSpec) -> Option<(f64, f64)> {
        self.pinned
            .as_ref()
            .filter(|(p, _)| p.transition == *spec)
            .map(|(_, w)| *w)
    }

    /// Output time the plan's `i`-th transition is committed (it can no longer change), seconds:
    /// an audition's result must be in before it.
    pub fn commit_at_s(&self, i: usize) -> Option<f64> {
        self.compiled.transitions.get(i).map(|t| t.start_s - LEAD_S)
    }

    /// How the plan's `i`-th transition was settled, when an audition settled it (TX-04).
    pub fn audition_note(&self, i: usize) -> Option<&AuditionNote> {
        let t = &self.plan.steps.get(i)?.transition;
        self.settled
            .iter()
            .rev()
            .find(|(s, _)| s == t)
            .map(|(_, n)| n)
    }

    /// The first planned (not committed) step's index, and the step.
    fn next_step(&self, now: u64) -> Option<(usize, &Step)> {
        let fixed = self.committed(now);
        self.plan.steps.get(fixed).map(|s| (fixed, s))
    }

    /// "X next: echo_out in 72 s, at bar 81" for the planned step into `t`.
    fn next_message(&self, t: TrackId, now: u64) -> String {
        let fixed = self.committed(now);
        let Some(step) = self.plan.steps[fixed..].iter().find(|s| s.track == t) else {
            return "planned".into();
        };
        let src = self
            .compiled
            .timeline
            .clips
            .get(fixed)
            .and_then(|c| c.warp.source_at(now + self.lead))
            .map_or(step.transition.outgoing_s, |f| f / self.sr);
        describe(step, src)
    }

    /// The host takes `t` from the shortlist (HU-06): it is mixed in next, as `play_next`,
    /// and its transition is a nudge.
    fn take(&mut self, t: TrackId, now: u64, id: &str) -> Ack {
        let before = self.next_step(now).map(|(i, s)| {
            let rank = self
                .shortlist(i)
                .and_then(|l| l.entries.iter().position(|e| e.step.track == t));
            (s.track, rank)
        });
        let ack = self.play_next(t, now, id);
        if !ack.accepted {
            return ack;
        }
        self.requested.retain(|q| *q != t);
        if !self.taken.contains(&t) {
            self.taken.push(t);
        }
        self.last_steer = before;
        self.replan(now);
        let what = self.next_message(t, now);
        self.accept(id, Some(t), &format!("next: {what}"))
    }

    /// Not `t` (default: the planned next song): left out of the DJ's own choices for
    /// `planner.requests.veto_songs` songs (HU-06).
    fn veto(&mut self, t: Option<TrackId>, now: u64, id: &str) -> Ack {
        let next = self.next_step(now).map(|(_, s)| s.track);
        let Some(t) = t.or(next) else {
            return Self::reject(id, "nothing planned to veto");
        };
        if !self.known(t) {
            return Self::reject(id, "unknown track");
        }
        if self.committed_tracks(now).contains(&t) {
            return Self::reject(id, "already mixing or played; use Skip");
        }
        self.last_steer = next.map(|n| (n, None));
        let fixed = self.committed(now);
        let until = self.prior.len() + fixed + 1 + self.config.planner.requests.veto_songs as usize;
        self.vetoes.retain(|(v, _)| *v != t);
        self.vetoes.push((t, until));
        self.taken.retain(|q| *q != t);
        if self.forced.is_some_and(|(f, _)| f == t) {
            self.forced = None;
        }
        // The DJ's own bridge picks of it go; a request for it stays.
        if !self.requested.contains(&t) {
            self.queue.retain(|q| *q != t);
        }
        let repin =
            self.pinned.as_ref().is_some_and(|(p, _)| p.track == t) && !self.requested.contains(&t);
        if let Some((_, window)) = self.pinned.take_if(|_| repin) {
            let sooner = self.skip_sooner;
            self.skip_sooner = false;
            // Skip again into another song, within the same window.
            let fixed = self.committed(now);
            let mut base = self.plan.clone();
            base.steps.truncate(fixed);
            let state = self.state_from(&base);
            let avoided: Vec<TrackId> = self.vetoes.iter().map(|(v, _)| *v).collect();
            self.planner.set_avoided(&avoided);
            if let Ok(step) = self.planner.skip(&state, window, &[], sooner) {
                self.pinned = Some((step, window));
                self.skip_sooner = sooner;
            }
        }
        self.replan(now);
        if self.requested.contains(&t) {
            return self.accept(
                id,
                None,
                "vetoed for the DJ's own choices; it was requested, so it still plays",
            );
        }
        match self.next_step(now) {
            Some((_, s)) => {
                let n = s.track;
                let what = self.next_message(n, now);
                let mut ack = self.accept(id, Some(n), &format!("instead: {what}"));
                ack.message = format!("instead: {what}");
                ack
            }
            None => self.accept(id, None, "vetoed"),
        }
    }

    /// The next transition uses `template`, if the pair allows it (HU-06).
    fn technique(&mut self, template: TemplateKind, now: u64, id: &str) -> Ack {
        let Some((i, step)) = self.next_step(now) else {
            return Self::reject(id, "nothing planned");
        };
        let to = step.track;
        let mut base = self.plan.clone();
        base.steps.truncate(i);
        let state = self.state_from(&base);
        let allowed = self.planner.techniques(&state, to).unwrap_or_default();
        if !allowed.iter().any(|s| s.transition.template == template) {
            let names: Vec<String> = allowed
                .iter()
                .map(|s| template_name(s.transition.template))
                .collect();
            return Self::reject(
                id,
                format!(
                    "{} is not possible into this song; it allows {}",
                    template_name(template),
                    names.join(", ")
                ),
            );
        }
        self.forced = Some((to, template));
        self.dirty = true;
        self.replan(now);
        let what = self.next_message(to, now);
        self.accept(id, Some(to), &format!("next: {what}"))
    }

    /// Records that someone asked for `t`.
    fn request(&mut self, t: TrackId) {
        if !self.requested.contains(&t) {
            self.requested.push(t);
        }
    }

    fn play_next(&mut self, t: TrackId, now: u64, id: &str) -> Ack {
        if !self.known(t) {
            return Self::reject(id, "unknown track");
        }
        if self.committed_tracks(now).contains(&t) {
            return Self::reject(id, "already playing or played");
        }
        self.queue.retain(|q| *q != t);
        // Next, unless that would push an earlier play_soon past its deadline.
        let base = self.committed(now) + 1 + usize::from(self.pinned.is_some());
        let at = (0..=self.queue.len())
            .find(|&k| {
                self.queue.iter().enumerate().skip(k).all(|(j, q)| {
                    self.deadlines
                        .iter()
                        .all(|(d_t, d)| d_t != q || base + j < *d)
                })
            })
            .unwrap_or(self.queue.len());
        self.queue.insert(at, t);
        // A pending skip now goes to this track. The song it was going to, when that was asked
        // for too, goes back to the head of the queue, unless that would miss its play_soon
        // deadline: then the skip keeps it and this track follows (TX-12: the soak with skips
        // on real music lost such a request).
        if at == 0
            && let Some((old, window)) = self.pinned.clone()
        {
            let back = (old.track != t
                && self.requested.contains(&old.track)
                && !self.queue.contains(&old.track))
            .then_some(old.track);
            let keeps =
                back.is_none_or(|x| self.deadlines.iter().all(|(d_t, d)| *d_t != x || base < *d));
            if keeps {
                let sooner = self.skip_sooner;
                self.pinned = None;
                self.skip_sooner = false;
                self.queue.remove(0);
                if let Some(x) = back {
                    self.queue.insert(0, x);
                }
                if !self.skip_into(now, t, window, sooner) {
                    self.queue.insert(0, t);
                }
            }
        }
        self.request(t);
        self.replan_with_dwell(now);
        let message = if at == 0 {
            "queued next".to_owned()
        } else {
            format!("queued after {at} track(s) owed to earlier requests")
        };
        self.accept(id, Some(t), &message)
    }

    fn play_soon(&mut self, t: TrackId, within: u32, now: u64, id: &str) -> Ack {
        if !self.known(t) {
            return Self::reject(id, "unknown track");
        }
        if self.committed_tracks(now).contains(&t) {
            return Self::reject(id, "already playing or played");
        }
        let fixed = self.committed(now);
        let base = fixed + 1 + usize::from(self.pinned.is_some());
        let deadline = fixed + within.max(1) as usize;
        if let Some(j) = self.queue.iter().position(|q| *q == t)
            && base + j <= deadline
        {
            self.deadlines.push((t, deadline));
            self.request(t);
            return self.accept(id, Some(t), "already on its way");
        }
        self.queue.retain(|q| *q != t);
        let slots = (deadline + 1).saturating_sub(base);
        if slots == 0 {
            return Self::reject(id, "a pending skip leaves no room before the deadline");
        }
        if self.queue.len() < slots {
            // Room at the end of the queue: bridge tracks when they improve the route.
            let mut base_plan = self.plan.clone();
            base_plan.steps.truncate(fixed);
            let mut state = self.state_from(&base_plan);
            state.history.extend(self.queue.iter().copied());
            let budget = (slots - self.queue.len()) as u32;
            let route = self
                .planner
                .route(&state, t, budget)
                .unwrap_or_else(|_| vec![t]);
            self.queue.extend(route);
        } else {
            // The latest place that still meets this deadline without breaking earlier ones.
            let keeps = |k: usize| {
                self.queue.iter().enumerate().skip(k).all(|(j, q)| {
                    self.deadlines
                        .iter()
                        .all(|(d_t, d)| d_t != q || base + j < *d)
                })
            };
            let Some(k) = (0..slots).rev().find(|&k| keeps(k)) else {
                return Self::reject(id, "conflicts with an earlier request's deadline");
            };
            self.queue.insert(k, t);
        }
        self.deadlines.push((t, deadline));
        self.request(t);
        self.replan(now);
        self.accept(id, Some(t), &format!("within {within} tracks"))
    }

    /// Replans; when a transition is still running, the incoming track first plays the minimum
    /// dwell before the next forced track.
    fn replan_with_dwell(&mut self, now: u64) {
        let fixed = self.committed(now);
        if let Some(i) = fixed.checked_sub(1)
            && self.running(now).is_some()
        {
            let dwell = f64::from(self.config.planner.requests.play_next_min_dwell_beats);
            let period = self
                .planner
                .beat_period(self.plan.steps[i].track)
                .unwrap_or(0.5);
            let step = &mut self.plan.steps[i];
            step.free_from_s = step.free_from_s.max(step.transition.incoming_s) + dwell * period;
        }
        self.replan(now);
    }

    /// Index of the transition whose outgoing track is still audible after `now + lead`.
    fn running(&self, now: u64) -> Option<usize> {
        let horizon = self.s(now + self.lead);
        let fixed = self.committed(now);
        (0..fixed)
            .rev()
            .find(|&i| self.compiled.transitions[i].outgoing_end_s > horizon)
    }

    /// Index of the transition whose outgoing song is out but whose tail still rings at `now`
    /// (an echo-out's repeats; any technique whose end is after its outgoing song's).
    fn ringing(&self, now: u64) -> Option<usize> {
        let heard = self.s(now);
        let fixed = self.committed(now);
        (0..fixed).rev().find(|&i| {
            let t = &self.compiled.transitions[i];
            t.start_s <= heard && t.end_s > heard
        })
    }

    fn skip(&mut self, now: u64, id: &str) -> Ack {
        let req = self.config.planner.requests.clone();
        if self.running(now).is_none()
            && let Some(i) = self.ringing(now)
        {
            // The outgoing song is leaving and only its tail rings: the press is about that
            // song, which is already going, not about the one that has just arrived (TX-12).
            // Before, the skip fell through to the song that had just arrived and left it
            // after its minimum stay. The answer says when the tail ends, from which a skip is
            // about the new song (TX-13: the console shows it; a press here is not lost
            // silently, and a double press does not skip two songs).
            return Ack {
                request_id: id.to_owned(),
                accepted: true,
                effective_at_s: Some(self.compiled.transitions[i].end_s),
                message: "transition already finishing: the last song's tail rings out and the \
                          new song stays; skip again once the tail ends to leave it"
                    .into(),
            };
        }
        if let Some(i) = self.running(now) {
            // A transition is running: finish it early.
            let t = &self.compiled.transitions[i];
            let from = now + self.lead;
            let period = self.planner.beat_period(t.from).unwrap_or(0.5);
            let remaining = t.outgoing_end_s - self.s(from);
            // Never cut the outgoing track before the incoming one sounds: during a tempo
            // ramp's lead-in (or an echo's build) the incoming track enters later, and a cut
            // within a few beats left silence until it did (GW-05: 4.2 s in the 12-hour soak).
            // The cut then lasts until a few beats after the entry.
            let lead_in = self
                .compiled
                .timeline
                .clips
                .get(i + 1)
                .filter(|c| c.media.track_id == t.to)
                .and_then(|c| c.warp.span())
                .map_or(0.0, |(start, _)| (self.s(start) - self.s(from)).max(0.0));
            let min = f64::from(req.skip_compress_min_beats) * period + lead_in;
            let max = (f64::from(req.skip_compress_max_beats) * period).max(min);
            if remaining <= max {
                return Ack {
                    request_id: id.to_owned(),
                    accepted: true,
                    effective_at_s: Some(t.outgoing_end_s),
                    message: "transition already finishing".into(),
                };
            }
            let over = remaining.clamp(min, max);
            self.plan.steps[i].cut_short = Some(CutShort {
                from_sample: from,
                over_s: over,
            });
            self.replan(now);
            return Ack {
                request_id: id.to_owned(),
                accepted: true,
                effective_at_s: Some(self.s(from)),
                message: format!("transition shortened to {over:.1} s"),
            };
        }
        let fixed = self.committed(now);
        let mut base = self.plan.clone();
        base.steps.truncate(fixed);
        let state = self.state_from(&base);
        let Some(current) = state.history.last().copied() else {
            return Self::reject(id, "nothing playing");
        };
        let clip = &self.compiled.timeline.clips[fixed.min(self.compiled.timeline.clips.len() - 1)];
        let at = now + self.lead;
        let Some(src) = clip.warp.source_at(at) else {
            return Self::reject(id, "current track is not playing");
        };
        let src_s = src / self.sr;
        let period = self.planner.beat_period(current).unwrap_or(0.5);
        if let Some((p, _)) = self.pinned.clone() {
            if self.skip_sooner {
                return self.accept(id, Some(p.track), "skip already pending, already sooner");
            }
            // Pressed again: sooner. The same target, within a few beats, a short technique.
            let window = (src_s, src_s + f64::from(req.skip_max_wait_beats) * period);
            return match self.planner.skip(&state, window, &[p.track], true) {
                Ok(step) => {
                    let what = describe(&step, src_s);
                    self.pinned = Some((step, window));
                    self.skip_sooner = true;
                    self.replan(now);
                    self.accept(id, Some(p.track), &format!("sooner: {what}"))
                }
                Err(e) => Self::reject(id, e.to_string()),
            };
        }
        // Skip asks the DJ to leave this song at the next good moment within the wait (after a
        // minimum stay for a song that has just arrived): exit, next song and technique are
        // chosen together. A requested song comes first; otherwise the planner chooses.
        // The minimum stay never pushes the move past the song: it starts while the song
        // still sounds, with room for the shortest crossfade. Without this a short song (or a
        // long stay) put the whole window after the song's end, and the set went quiet until
        // it (GW-05: 18 s in the 3-hour soak, a 25 s song).
        let latest = self.planner.track(current).map_or(f64::INFINITY, |t| {
            t.audible_end_s() - self.config.planner.transitions.express_crossfade_s
        });
        let mut from = src_s.max((state.current_free_from_s + req.skip_min_stay_s).min(latest));
        // Nor past the song's last phrase: when no phrase start lies in the window (a short
        // song, near its end), it opens at the last one still ahead, so the skip leaves on a
        // phrase a little before the minimum stay is over rather than on a bare downbeat
        // (TX-12: three in 31 skips of a soak left off the phrase).
        let exits = self.planner.skip_exits_s(current);
        let in_window = |t: f64| t >= from - 1e-3 && t <= from + req.skip_max_wait_s;
        if !exits.iter().any(|&t| in_window(t))
            && let Some(&t) = exits.iter().rev().find(|&&t| {
                t >= src_s + self.config.planner.transitions.express_crossfade_s && t < from
            })
        {
            from = t;
        }
        let mut window = (from, from + req.skip_max_wait_s);
        let targets: Vec<TrackId> = self.queue.first().copied().into_iter().collect();
        // No phrase start is left in the song (pressed in its last phrase) and the DJ is
        // already leaving within the wait: the planned move stays, chosen by the sequencer's
        // own standards, rather than a bare downbeat (TX-12). Not for the dead-air guard,
        // which wants out at once.
        let no_phrase = !exits.iter().any(|&t| t >= window.0 - 1e-3 && t <= window.1);
        let planned = self
            .plan
            .steps
            .get(fixed)
            .filter(|s| {
                no_phrase
                    && id != DEAD_AIR_CALLER
                    && s.transition.outgoing == current
                    && targets.iter().all(|t| *t == s.track)
                    && s.transition.outgoing_s >= src_s
                    && s.transition.outgoing_s <= window.1
            })
            .cloned();
        let found = match planned {
            Some(step) => {
                window.0 = window.0.min(step.transition.outgoing_s);
                Ok(step)
            }
            None => self.planner.skip(&state, window, &targets, false),
        };
        match found {
            Ok(step) => {
                let next = step.track;
                let what = describe(&step, src_s);
                self.queue.retain(|q| *q != next);
                self.pinned = Some((step, window));
                self.skip_sooner = false;
                self.pinned_dead_air = id == DEAD_AIR_CALLER;
                self.replan(now);
                self.accept(id, Some(next), &format!("skipping: {what}"))
            }
            Err(e) => Self::reject(id, e.to_string()),
        }
    }

    /// Pins a skip from the current track into `next` within `window` (`sooner`: a short
    /// technique). Returns whether one was found.
    fn skip_into(&mut self, now: u64, next: TrackId, window: (f64, f64), sooner: bool) -> bool {
        let fixed = self.committed(now);
        let mut base = self.plan.clone();
        base.steps.truncate(fixed);
        let state = self.state_from(&base);
        match self.planner.skip(&state, window, &[next], sooner) {
            Ok(step) => {
                self.pinned = Some((step, window));
                self.skip_sooner = sooner;
                true
            }
            Err(_) => false,
        }
    }

    /// Advances the session to `now`: replans if the plan horizon moved, and forces a skip if
    /// the output has been silent for too long (dead-air guard). Returns the timeline to send to
    /// the engine when it changed.
    pub fn update(&mut self, now: u64, quiet_samples: u64) -> Option<Timeline> {
        let dead_air = (self.config.engine.output.dead_air_max_s * self.sr) as u64;
        // A pending skip that has not started does not excuse the silence: the guard makes it
        // sooner (once; a sooner skip is left to start).
        if now > dead_air
            && quiet_samples >= dead_air
            && (self.pinned.is_none() || !self.skip_sooner)
            && self.running(now).is_none()
        {
            self.error("dead air: a forced skip");
            let _ = self.skip(now, DEAD_AIR_CALLER);
        }
        let planned_after = self.plan.steps.len().saturating_sub(self.committed(now));
        if planned_after < self.plan_ahead() || self.dirty {
            self.replan(now);
        }
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        self.revision += 1;
        Some(self.window(now))
    }

    /// The timeline for the engine: clips still sounding or planned, starting at `now + lead`.
    pub fn window(&self, now: u64) -> Timeline {
        let keep = (KEEP_BEHIND_S * self.sr) as u64;
        let clips = self
            .compiled
            .timeline
            .clips
            .iter()
            .filter(|c| c.warp.span().is_some_and(|(_, end)| end + keep >= now))
            .cloned()
            .collect();
        Timeline {
            revision: self.revision,
            // The first timeline starts at once; later ones beyond what is already rendered.
            start_sample: if self.revision <= 1 {
                now
            } else {
                now + self.lead
            },
            clips,
            ..self.compiled.timeline.clone()
        }
    }

    /// Tracks the engine needs loaded now: those of the current window.
    pub fn wanted(&self, now: u64) -> Vec<TrackId> {
        let set: BTreeSet<TrackId> = self
            .window(now)
            .clips
            .iter()
            .map(|c| c.media.track_id)
            .collect();
        set.into_iter().collect()
    }

    /// The planner.
    pub fn planner(&self) -> &Planner {
        &self.planner
    }

    /// Index of the pending skip's transition in the plan, if a skip is pending.
    pub fn pending_skip_index(&self) -> Option<usize> {
        let (p, _) = self.pinned.as_ref()?;
        // What an audition settled for the skip plays in its place (TX-04).
        let plays = self
            .auditions
            .iter()
            .find(|(predicted, _)| *predicted == p.transition)
            .map(|(_, s)| &s.transition);
        self.plan
            .steps
            .iter()
            .position(|s| s.transition == p.transition || Some(&s.transition) == plays)
    }

    /// The songs the DJ compared for the plan's `i`-th step, when it chose the song itself.
    pub fn shortlist(&self, i: usize) -> Option<&Shortlist> {
        self.shortlists.get(i).and_then(Option::as_ref)
    }

    /// Why the `i`-th transition of the plan happens.
    pub fn cause(&self, i: usize) -> Cause {
        self.causes.get(i).copied().unwrap_or_default()
    }

    /// The set-wide number of the plan's `i`-th transition, counting from 1 (a resumed set
    /// continues the count of the set it resumes).
    pub fn transition_number(&self, i: usize) -> u64 {
        (self.prior.len() + i + 1) as u64
    }

    /// How many of the plan's transitions have started sounding by output sample `now`.
    pub fn transitions_started(&self, now: u64) -> usize {
        let now_s = self.s(now);
        self.compiled
            .transitions
            .iter()
            .take_while(|t| t.start_s <= now_s)
            .count()
    }

    /// The record of the plan's `i`-th transition (ADR 0027), or `None` past the plan.
    pub fn record(&self, i: usize, ctx: &RecordContext<'_>) -> Option<TransitionRecord> {
        let step = self.plan.steps.get(i)?;
        let placed = self.compiled.transitions.get(i)?;
        let spec = &step.transition;
        let order = self.plan.order();
        let from = self.planner.track(spec.outgoing);
        let to = self.planner.track(spec.incoming);
        let point = |t: Option<&dj_planner::PlanTrack>, bar: Option<i32>| {
            let bar = bar?;
            let analysis = t?.analysis()?;
            let map = analysis.mix_map.as_ref()?;
            map.points.iter().find(|p| p.bar == bar).cloned()
        };
        let share = |t: Option<&dj_planner::PlanTrack>, at: f64| {
            t.map(|t| t.duration_s)
                .filter(|d| *d > 0.0)
                .map_or(0.0, |d| at / d)
        };
        let provenance = from
            .and_then(dj_planner::PlanTrack::analysis)
            .map(|a| a.provenance.clone());
        let (outgoing_pitch, outgoing_free_from_s) = match i.checked_sub(1) {
            Some(k) => (
                self.plan.steps[k].transition.pitch_shift_semitones,
                self.plan.steps[k].free_from_s,
            ),
            None => (0, self.plan.first_start_s),
        };
        let mut played = self.prior.clone();
        played.extend(order[..i].iter().copied());
        // Its clips: outgoing, incoming, then any it added (EN-02).
        let (clips, roles): (Vec<_>, Vec<_>) = self
            .compiled
            .transition_clips(i)
            .into_iter()
            .map(|(c, role)| (c.clone(), role))
            .unzip();
        let roles = if roles == dj_core::transition::ClipRole::TWO_CLIPS {
            Vec::new()
        } else {
            roles
        };
        let timeline = Timeline {
            clips,
            ..self.compiled.timeline.clone()
        };
        let planner_config = serde_json::to_vec(self.planner.config())
            .map(|b| dj_core::ids::Digest::of_bytes(&b).to_string())
            .unwrap_or_default();
        let number = self.transition_number(i);
        Some(TransitionRecord {
            kind: "transition".into(),
            id: transition_id(ctx.session_id, number),
            recipe: recipe(spec),
            at_unix_ms: ctx.at_unix_ms,
            session_id: ctx.session_id.to_owned(),
            from: (ctx.track)(spec.outgoing),
            to: (ctx.track)(spec.incoming),
            spec: spec.clone(),
            start_s: placed.start_s,
            pivot_s: placed.pivot_s,
            outgoing_end_s: placed.outgoing_end_s,
            end_s: placed.end_s,
            exit_point: point(from, spec.outgoing_bar),
            entry_point: point(to, spec.incoming_bar),
            exit_share: share(from, spec.outgoing_s),
            entry_share: share(to, spec.incoming_s),
            cost: step.cost,
            cost_parts: step.parts,
            shortlist: self
                .shortlist(i)
                .map(|list| {
                    list.entries
                        .iter()
                        .map(|e| Candidate {
                            track: e.step.track,
                            template: e.step.transition.template,
                            cost: e.step.cost,
                            parts: e.step.parts,
                            path_cost: e.path_cost,
                            chosen: e.chosen,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            chosen_rank: self.shortlist(i).map(|l| l.chosen_rank),
            predicted: placed
                .predicted
                .map(|(hole_lu, jump_db)| Predicted { hole_lu, jump_db }),
            cause: self.cause(i),
            cut_short: step.cut_short.is_some(),
            style: Some(self.planner.style()),
            situation: Situation {
                played,
                position: self.prior.len() + i + 1,
                set_length: self.pool_at(self.prior.len() + i + 1),
                outgoing_pitch,
                outgoing_free_from_s,
                skip_window: self.windows.get(i).copied().flatten(),
                recent: recent_before(&self.plan, i, self.planner.config()),
                seed: Some(self.seed(&self.plan)),
            },
            build: BuildInfo {
                commit: ctx.commit.to_owned(),
                planner_version: dj_planner::PLANNER_VERSION,
                analyzer_version: provenance.as_ref().map(|p| p.analyzer_version),
                beat_tracker: provenance.as_ref().map(|p| p.beat_tracker.clone()),
                key_detector: provenance.as_ref().map(|p| p.key_detector.clone()),
                analysis_fingerprint: provenance
                    .as_ref()
                    .map(|p| p.config_fingerprint.to_string()),
                planner_config,
            },
            timeline,
            roles,
            audition: self.audition_note(i).cloned(),
        })
    }

    /// The detail of the plan's `i`-th transition (HU-05): alignment, automation, prediction
    /// and trace. With `techniques`, also the best option of each technique for the pair
    /// (costly: only for the next transition).
    pub fn transition_detail(
        &self,
        i: usize,
        session_id: &str,
        techniques: bool,
    ) -> Option<crate::transition_detail::TransitionDetailView> {
        use crate::transition_detail::{
            CandidateView, DeckView, PredictionView, TechniqueView, TransitionDetailView, lane_at,
            lanes, warp,
        };
        let step = self.plan.steps.get(i)?;
        let placed = self.compiled.transitions.get(i)?;
        let spec = &step.transition;
        let sr = self.sr;
        let pivot = (placed.pivot_s * sr).round().max(0.0) as u64;
        let deck =
            |clip: &dj_core::timeline::Clip, role: dj_core::transition::ClipRole| -> DeckView {
                let native = self
                    .planner
                    .beat_period(clip.media.track_id)
                    .map(|p| 60.0 / p);
                DeckView {
                    track: clip.media.track_id.to_string(),
                    role,
                    sources: clip.sources.clone(),
                    warp: warp(clip, sr),
                    lanes: lanes(&clip.lanes, sr),
                    trim_db: clip.trim_db,
                    native_bpm: native,
                    played_bpm: native.zip(clip.warp.ratio_at(pivot)).map(|(b, r)| b * r),
                    pitch_semitones: lane_at(clip.lanes.pitch_semitones.as_ref(), pivot, 0.0),
                }
            };
        let point = |id: TrackId, bar: Option<i32>| {
            let analysis = self.planner.track(id)?.analysis()?;
            let map = analysis.mix_map.as_ref()?;
            map.points.iter().find(|p| Some(p.bar) == bar).cloned()
        };
        let sel = &self.planner.config().selection;
        let prediction = self.planner.predict(spec).map(|p| PredictionView {
            start_s: placed.pivot_s + p.from_s,
            step_s: p.step_s,
            mix_lufs: p.mix.iter().map(|v| *v as f32).collect(),
            a_lufs: p.a.iter().map(|v| *v as f32).collect(),
            b_lufs: p.b.iter().map(|v| *v as f32).collect(),
            hole_lu: p.hole_lu,
            jump_db: p.jump_db,
            hole_limit_lu: sel.hole_tolerance_lu,
            jump_limit_db: if spec.declarations().moment {
                sel.drop_jump_tolerance_db
            } else {
                sel.jump_tolerance_db
            },
        });
        let shortlist = self.shortlist(i);
        let techniques = if techniques {
            let mut base = self.plan.clone();
            base.steps.truncate(i);
            let state = self.state_from(&base);
            self.planner
                .techniques(&state, spec.incoming)
                .unwrap_or_default()
                .into_iter()
                .map(|s| TechniqueView {
                    template: s.transition.template,
                    cost: s.cost,
                    parts: s.parts,
                    exit_s: s.transition.outgoing_s,
                    entry_s: s.transition.incoming_s,
                    length_beats: s.transition.length_beats,
                })
                .collect()
        } else {
            Vec::new()
        };
        Some(TransitionDetailView {
            id: transition_id(session_id, self.transition_number(i)),
            recipe: recipe(spec),
            template: spec.template,
            from: spec.outgoing.to_string(),
            to: spec.incoming.to_string(),
            start_s: placed.start_s,
            pivot_s: placed.pivot_s,
            outgoing_end_s: placed.outgoing_end_s,
            end_s: placed.end_s,
            spec: spec.clone(),
            cause: self.cause(i),
            cost: step.cost,
            parts: step.parts,
            shortlist: shortlist
                .map(|l| {
                    l.entries
                        .iter()
                        .map(|e| CandidateView {
                            track: e.step.track.to_string(),
                            template: e.step.transition.template,
                            cost: e.step.cost,
                            parts: e.step.parts,
                            path_cost: e.path_cost,
                            chosen: e.chosen,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            chosen_rank: shortlist.map(|l| l.chosen_rank),
            techniques,
            // Outgoing, incoming, then any clip it added (EN-02).
            decks: self
                .compiled
                .transition_clips(i)
                .into_iter()
                .map(|(c, role)| deck(c, role))
                .collect(),
            exit_point: point(spec.outgoing, spec.outgoing_bar),
            entry_point: point(spec.incoming, spec.incoming_bar),
            prediction,
            measured: None,
            audition: self.audition_note(i).cloned(),
            style: Some(self.planner.style()),
        })
    }

    /// A snapshot for operators.
    pub fn status(&self, now: u64) -> SessionStatus {
        let fixed = self.committed(now);
        // What is heard, not what is committed: a transition counts from when it audibly
        // starts, and the current track is the outgoing one until halfway through it (or its
        // pivot, if later).
        let now_s = self.s(now);
        let order = self.plan.order();
        let started = self
            .compiled
            .transitions
            .iter()
            .take_while(|t| t.start_s <= now_s)
            .count();
        let running = started
            .checked_sub(1)
            .filter(|&i| self.compiled.transitions[i].outgoing_end_s > now_s);
        let index = match running {
            Some(i) => {
                let t = &self.compiled.transitions[i];
                // Halfway, but never before the incoming track is heard (an echo-out builds
                // on the outgoing track before its pivot).
                if now_s < ((t.start_s + t.outgoing_end_s) / 2.0).max(t.pivot_s) {
                    i
                } else {
                    i + 1
                }
            }
            None => started,
        };
        let current = order
            .get(index)
            .copied()
            .unwrap_or_else(|| order.last().copied().unwrap_or(self.plan.first));
        let transition = running.map(|i| {
            let t = &self.compiled.transitions[i];
            (t.template, t.from, t.to, t.outgoing_end_s)
        });
        let upcoming = self.compiled.transitions[started..]
            .iter()
            .map(|t| (t.template, t.to, t.start_s))
            .collect();
        // Clips are in play order: the current track's clip is the `index`-th. Before its
        // audio starts (an entry's tempo ramp or echo build), there is no position yet.
        let clip = self
            .compiled
            .timeline
            .clips
            .get(index)
            .filter(|c| c.media.track_id == current);
        let position_s = clip
            .and_then(|c| c.warp.source_at(now))
            .map(|src| src / self.sr);
        let rate = clip.and_then(|c| c.warp.ratio_at(now));
        SessionStatus {
            style: self.planner.style(),
            now_s: self.s(now),
            current,
            transition,
            upcoming,
            revision: self.revision,
            errors: self.errors,
            position_s,
            rate,
            requests: self.requests(fixed),
            pending_skip: self.pinned.as_ref().and_then(|(p, _)| {
                self.compiled
                    .transitions
                    .iter()
                    .find(|t| t.to == p.track && t.start_s >= self.s(now))
                    .map(|t| {
                        (
                            t.template,
                            t.to,
                            t.start_s,
                            t.outgoing_end_s,
                            self.skip_sooner,
                        )
                    })
            }),
        }
    }

    /// Pending requests in play order, with the tracks a `play_soon` may still take.
    fn requests(&self, fixed: usize) -> Vec<(TrackId, Option<u32>)> {
        let pinned = self.pinned.as_ref().map(|(p, _)| p.track);
        pinned
            .into_iter()
            .chain(self.queue.iter().copied())
            .filter(|t| self.requested.contains(t))
            .map(|t| {
                let within = self
                    .deadlines
                    .iter()
                    .filter(|(d_t, _)| *d_t == t)
                    .map(|(_, d)| d.saturating_sub(fixed) as u32)
                    .min();
                (t, within)
            })
            .collect()
    }

    /// Checks the session's own invariants (for tests and `dj soak`).
    pub fn check(&self) -> Result<(), String> {
        let order = self.plan.order();
        let full: Vec<TrackId> = self
            .prior
            .iter()
            .copied()
            .chain(order.iter().copied())
            .collect();
        for w in full.windows(2) {
            if w[0] == w[1] {
                return Err("a track follows itself".into());
            }
        }
        for (i, t) in full.iter().enumerate().skip(self.prior.len()) {
            // The pool the track was chosen from (it grows and shrinks, PF-03).
            let n = self.pool_at(i);
            if n > 1 {
                let span = (n / 2).max(1);
                let start = i.saturating_sub(span);
                if full[start..i].contains(t) {
                    return Err(format!("track repeated within {span} tracks"));
                }
            }
        }
        for (i, step) in self.plan.steps.iter().enumerate() {
            let prev = if i == 0 {
                self.plan.first
            } else {
                self.plan.steps[i - 1].track
            };
            if step.transition.outgoing != prev || step.transition.incoming != step.track {
                return Err(format!("step {i} does not chain"));
            }
        }
        for (t, d) in &self.deadlines {
            match order.iter().position(|x| x == t) {
                Some(pos) if pos > *d => {
                    return Err(format!("play_soon deadline missed: at {pos}, due by {d}"));
                }
                Some(_) => {}
                None if !self.queue.contains(t) => {
                    return Err("a play_soon request was lost".into());
                }
                None => {}
            }
        }
        // One clip per track in play order, then the clips transitions added, each declared
        // (a tease ends before its song's real entry): nothing else repeats (EN-02).
        self.compiled.check_clips(&order)?;
        let limits = dj_core::timeline::TimelineLimits {
            decks: self.config.engine.decks,
            ..Default::default()
        };
        self.compiled
            .timeline
            .validate(&limits)
            .map_err(|e| e.to_string())
    }
}

/// A technique's wire name (`echo_out`).
fn template_name(t: TemplateKind) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{t:?}"))
}

/// What a pending skip will do, for the operator: the technique and when it starts, counted
/// from `now_src_s` in the outgoing song's time.
fn describe(step: &Step, now_src_s: f64) -> String {
    let t = &step.transition;
    let template = serde_json::to_value(t.template)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{:?}", t.template));
    let wait = (t.outgoing_s - now_src_s).max(0.0);
    match t.outgoing_bar {
        Some(bar) => format!("{template} in {wait:.0} s, at bar {bar}"),
        None => format!("{template} in {wait:.0} s"),
    }
}

/// What variety remembers before step `i` of `plan` (TX-03): the techniques of the last
/// `planner.variety.window` steps before it, oldest first.
fn recent_before(
    plan: &SetPlan,
    i: usize,
    cfg: &dj_core::config::PlannerConfig,
) -> Vec<dj_planner::RecentTechnique> {
    let window = cfg.variety.history();
    let end = i.min(plan.steps.len());
    plan.steps[end.saturating_sub(window)..end]
        .iter()
        .map(|s| dj_planner::RecentTechnique::of(&s.transition))
        .collect()
}

#[cfg(test)]
mod tests {
    use dj_core::ids::{Digest, TrackId};

    use super::*;

    #[test]
    fn every_command_kind_serializes_for_the_log() {
        let t = TrackId(Digest::of_bytes(b"t"));
        for kind in [
            CommandKind::PlayNext(t),
            CommandKind::PlaySoon {
                track: t,
                within: Some(2),
            },
            CommandKind::Skip,
            CommandKind::Status,
        ] {
            let entry = LogEntry {
                at_s: 1.0,
                command: Command {
                    caller: "c".into(),
                    request_id: "r".into(),
                    idempotency_key: None,
                    kind,
                },
                ack: Ack {
                    request_id: "r".into(),
                    accepted: true,
                    effective_at_s: None,
                    message: String::new(),
                },
            };
            let text = serde_json::to_string(&entry).unwrap();
            let back: LogEntry = serde_json::from_str(&text).unwrap();
            assert_eq!(back, entry);
        }
    }
}

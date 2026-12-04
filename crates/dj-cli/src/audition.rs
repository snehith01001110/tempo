//! Auditioning the next transition in the live process (TX-04, ADR 0034): a background thread
//! renders the planner's candidates through the offline engine and measures them, and the
//! control loop hands the result to the session as a command (so the command log replays it).
//!
//! Audio first: the thread runs at background priority under the scheduler of heavy jobs
//! (PF-07); the control loop never waits for it; the plan is made from the prediction at once
//! and upgraded when the audition returns, never after the transition's commit point; it
//! reuses the audio already loaded (shared buffers); and it stops for the rest of the session
//! if the engine reports an underrun while it works.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use dj_audit::audition::{Auditioner, Limits, Outcome};
use dj_core::analysis::TrackAnalysis;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::{AuditionResult, PlanTrack, Planner, SetPlan, SetState, Step};

/// How long before a transition's commit point its audition must be in, seconds: a control-loop
/// tick and the handing over to spare.
const COMMIT_MARGIN_S: f64 = 0.25;

/// A transition to audition.
pub(crate) struct Job {
    /// The set before it (its last step the transition into the outgoing song).
    pub(crate) plan: SetPlan,
    /// The planner's state there.
    pub(crate) state: SetState,
    /// The prediction's pick.
    pub(crate) chosen: Step,
    /// The songs it may touch (the one before the outgoing song, the outgoing and incoming
    /// songs), as the session's planner holds them.
    pub(crate) tracks: Vec<PlanTrack>,
    /// Their audio, shared with the player.
    pub(crate) media: HashMap<TrackId, Arc<TrackBuffer>>,
    /// Their vocal lines, where known.
    pub(crate) vocal_lines: HashMap<TrackId, Vec<(f64, f64)>>,
    /// The mashup map's entries the session's planner keeps among them (TX-07).
    pub(crate) mashups: Vec<dj_core::mashup::MashupFit>,
    /// Where the stems of those with stems ready are read from (TX-06), if the build
    /// separates: stem techniques are auditioned as they play.
    pub(crate) stems: Option<crate::library::StemSource>,
    /// A skip: the short form, its candidates inside the skip's window (seconds of the
    /// outgoing song, TX-12).
    pub(crate) skip: Option<(f64, f64)>,
    /// Wall-clock instant it must be done by.
    pub(crate) deadline: Instant,
}

/// What came back.
pub(crate) struct Done {
    /// For the session.
    pub(crate) result: AuditionResult,
    /// The outcome, for the measurer and the log.
    pub(crate) outcome: Outcome,
}

/// The background auditioner of one live set.
pub(crate) struct Auditions {
    jobs: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Result<Done, String>>,
    busy: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    last_xruns: u64,
    /// The prediction's pick handed over last, so it is not handed over twice.
    pending: Option<dj_core::transition::TransitionSpec>,
}

impl Auditions {
    /// Starts the background thread.
    pub(crate) fn start(config: &Config, jobs: Option<crate::jobs::Scheduler>) -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let (done_tx, done_rx) = mpsc::channel();
        let busy = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let (b, st, cfg) = (Arc::clone(&busy), Arc::clone(&stopped), config.clone());
        let thread = std::thread::Builder::new()
            .name("dj-audition".into())
            .spawn(move || {
                crate::ffi::enter_background_priority_thread();
                while let Ok(job) = jobs_rx.recv() {
                    if st.load(Ordering::Acquire) {
                        continue;
                    }
                    // One heavy job among others (PF-07): audition goes first among them.
                    let ticket = jobs
                        .as_ref()
                        .map(|j| j.register(crate::jobs::JobKind::Audition));
                    if ticket.as_ref().is_some_and(|t| !t.checkpoint_unless(&st))
                        || st.load(Ordering::Acquire)
                    {
                        continue;
                    }
                    b.store(true, Ordering::Release);
                    let result = audition(&cfg, &job);
                    drop(ticket);
                    b.store(false, Ordering::Release);
                    if done_tx.send(result).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            jobs: Some(jobs_tx),
            done: done_rx,
            busy,
            stopped,
            thread,
            last_xruns: 0,
            pending: None,
        }
    }

    /// Whether `chosen` was handed over already.
    pub(crate) fn handed(&self, chosen: &Step) -> bool {
        self.pending.as_ref() == Some(&chosen.transition)
    }

    /// Hands a transition over.
    pub(crate) fn add(&mut self, job: Job) {
        if self.stopped.load(Ordering::Acquire) {
            return;
        }
        self.pending = Some(job.chosen.transition.clone());
        if let Some(tx) = &self.jobs {
            let _ = tx.send(job);
        }
    }

    /// Auditioning was stopped for this session.
    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// Watches for underruns and returns finished auditions. Returns `Some(reason)` once, when
    /// auditioning stops for the session.
    pub(crate) fn poll(&mut self, xruns: u64) -> (Vec<Result<Done, String>>, Option<String>) {
        let mut stopped_now = None;
        if xruns > self.last_xruns
            && self.busy.load(Ordering::Acquire)
            && !self.stopped.swap(true, Ordering::AcqRel)
        {
            stopped_now = Some(
                "an underrun while a transition was being auditioned: auditioning stopped for \
                 this set (transitions play as predicted)"
                    .to_owned(),
            );
        }
        self.last_xruns = xruns;
        (self.done.try_iter().collect(), stopped_now)
    }
}

impl Drop for Auditions {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Closing the queue ends the thread after the job in hand, whose result nobody reads.
        // It is not waited for: a stop or a new folder answers at once (within the API's
        // reply time) even while a render runs.
        self.jobs = None;
        drop(self.thread.take());
    }
}

/// The wall-clock deadline for a transition committed at output time `commit_s` when output is
/// at `now_s` and plays at real time: its commit point, less a margin; and at most the
/// configured budget (or a skip's deadline) from now.
pub(crate) fn deadline(config: &Config, now_s: f64, commit_s: f64, skip: bool) -> Instant {
    let a = &config.planner.audition;
    let budget = if skip { a.skip_deadline_s } else { a.budget_s };
    let until_commit = (commit_s - now_s - COMMIT_MARGIN_S).max(0.0);
    Instant::now() + Duration::from_secs_f64(budget.min(until_commit))
}

/// Auditions one job.
pub(crate) fn audition(config: &Config, job: &Job) -> Result<Done, String> {
    // A planner of the songs the transition touches: the pair's options and costs are the
    // session planner's (they depend on the two songs, the state and the configuration).
    let mut planner = Planner::new(job.tracks.clone(), config);
    planner.add_mashups(&job.mashups);
    let analyses: HashMap<TrackId, Arc<TrackAnalysis>> = job
        .tracks
        .iter()
        .filter_map(|t| t.analysis.clone().map(|a| (t.id, a)))
        .collect();
    let mut auditioner = Auditioner::new(config, &analyses, &job.vocal_lines);
    if let Some(source) = job.stems.clone() {
        let sr = config.engine.sample_rate_hz;
        let ready = job
            .tracks
            .iter()
            .filter(|t| t.has_stems)
            .map(|t| t.id)
            .collect();
        auditioner = auditioner.with_stems(
            Box::new(move |id, mix, spans| source.load(id, mix, spans, sr)),
            ready,
        );
    }
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        job.media
            .get(&id)
            .cloned()
            .ok_or_else(|| EngineError::Load(format!("track {id} is not loaded")))
    };
    let mut limits = match job.skip {
        Some(window) => Limits::skip(config, Instant::now(), window),
        None => Limits::of(config),
    };
    limits.deadline = Some(
        limits
            .deadline
            .map_or(job.deadline, |d| d.min(job.deadline)),
    );
    let outcome = auditioner
        .audition(
            &planner,
            &job.plan,
            &job.state,
            &job.chosen,
            limits,
            &mut load,
        )
        .map_err(|e| e.to_string())?;
    Ok(Done {
        result: outcome.result(&job.chosen),
        outcome,
    })
}

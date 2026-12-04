//! Measuring every transition that was played (FB-05): after a transition is over, a
//! background thread renders it again from its record's timeline excerpt and scores it with the
//! audit's scorecard, so ratings can be compared with what was played, not only with what the
//! planner predicted.
//!
//! Audio first: the thread runs at background priority, the control loop never waits for it,
//! it reuses the audio already loaded (shared buffers, nothing decoded again), and it stops
//! for the rest of the session if the engine reports an underrun while it works.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use dj_core::analysis::TrackAnalysis;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::timeline::Timeline;
use dj_engine::{EngineError, TrackBuffer};
use dj_planner::PlacedTransition;
use serde::{Deserialize, Serialize};

/// Seconds after a transition's end before it is measured (its effect tails are over).
const AFTER_END_S: f64 = 12.0;

/// One line of `transitions.jsonl` with `"kind": "measured"`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct MeasuredLine {
    /// Always `"measured"`.
    pub(crate) kind: String,
    /// The transition.
    pub(crate) id: String,
    /// Its recipe.
    pub(crate) recipe: String,
    /// Wall-clock time of the measurement, milliseconds since the Unix epoch.
    pub(crate) at_unix_ms: u64,
    /// The scorecard and the mix's loudness around it.
    #[serde(flatten)]
    pub(crate) measured: dj_audit::MeasuredTransition,
    /// Every gate met.
    pub(crate) passed: bool,
}

/// A transition waiting to be measured.
pub(crate) struct Job {
    pub(crate) id: String,
    pub(crate) recipe: String,
    pub(crate) timeline: Timeline,
    pub(crate) placed: PlacedTransition,
    /// The two songs' audio, shared with the player.
    pub(crate) media: HashMap<TrackId, Arc<TrackBuffer>>,
    pub(crate) analyses: HashMap<TrackId, Arc<TrackAnalysis>>,
}

/// The background measurer of one live set.
pub(crate) struct Measurer {
    waiting: Vec<Job>,
    jobs: Option<mpsc::Sender<Job>>,
    done: mpsc::Receiver<Result<MeasuredLine, String>>,
    /// Set while a job is being measured.
    busy: Arc<AtomicBool>,
    /// Measuring was stopped for this session.
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    last_xruns: u64,
    /// The live process's scheduler of heavy jobs, told of every underrun.
    scheduler: Option<crate::jobs::Scheduler>,
}

impl Measurer {
    /// Starts the background thread.
    pub(crate) fn start(config: &Config, jobs: Option<crate::jobs::Scheduler>) -> Self {
        let (jobs_tx, jobs_rx) = mpsc::channel::<Job>();
        let (done_tx, done_rx) = mpsc::channel();
        let busy = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let (b, st, cfg) = (Arc::clone(&busy), Arc::clone(&stopped), config.clone());
        let thread_jobs = jobs.clone();
        let thread = std::thread::Builder::new()
            .name("dj-measure".into())
            .spawn(move || {
                crate::ffi::enter_background_priority_thread();
                while let Ok(job) = jobs_rx.recv() {
                    if st.load(Ordering::Acquire) {
                        continue;
                    }
                    // One heavy job among others (PF-07): wait for the right of way.
                    let ticket = thread_jobs
                        .as_ref()
                        .map(|j| j.register(crate::jobs::JobKind::Measure));
                    // Stopping the set gives up the wait (the measurer's drop joins this thread).
                    if ticket.as_ref().is_some_and(|t| !t.checkpoint_unless(&st))
                        || st.load(Ordering::Acquire)
                    {
                        continue;
                    }
                    b.store(true, Ordering::Release);
                    let result = measure(&cfg, &job);
                    drop(ticket);
                    b.store(false, Ordering::Release);
                    if done_tx.send(result).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            waiting: Vec::new(),
            jobs: Some(jobs_tx),
            done: done_rx,
            busy,
            stopped,
            thread,
            last_xruns: 0,
            scheduler: jobs,
        }
    }

    /// Queues a transition; it is measured once output passes its end.
    pub(crate) fn add(&mut self, job: Job) {
        if !self.stopped.load(Ordering::Acquire) {
            self.waiting.push(job);
        }
    }

    /// Hands over the transitions that are over by output time `now_s`, watches for
    /// underruns, and returns finished measurements. Returns `Some(reason)` once, when
    /// measuring stops for the session.
    pub(crate) fn poll(
        &mut self,
        now_s: f64,
        xruns: u64,
    ) -> (Vec<Result<MeasuredLine, String>>, Option<String>) {
        let mut stopped_now = None;
        if xruns > self.last_xruns
            && let Some(j) = &self.scheduler
        {
            j.underrun(std::time::Instant::now());
        }
        if xruns > self.last_xruns
            && self.busy.load(Ordering::Acquire)
            && !self.stopped.swap(true, Ordering::AcqRel)
        {
            self.waiting.clear();
            stopped_now = Some(
                "an underrun while a transition was being measured: measuring stopped for this \
                 set (dj feedback measure can do it later)"
                    .to_owned(),
            );
        }
        self.last_xruns = xruns;
        if !self.stopped.load(Ordering::Acquire) {
            let (ready, wait): (Vec<Job>, Vec<Job>) = self
                .waiting
                .drain(..)
                .partition(|j| j.placed.end_s.max(j.placed.outgoing_end_s) + AFTER_END_S <= now_s);
            self.waiting = wait;
            if let Some(tx) = &self.jobs {
                for job in ready {
                    let _ = tx.send(job);
                }
            }
        }
        (self.done.try_iter().collect(), stopped_now)
    }
}

impl Drop for Measurer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Closing the queue ends the thread after the job in hand.
        self.jobs = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Measures one job.
pub(crate) fn measure(config: &Config, job: &Job) -> Result<MeasuredLine, String> {
    // The player's buffers, shared: nothing is copied or decoded again.
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        job.media
            .get(&id)
            .cloned()
            .ok_or_else(|| EngineError::Load(format!("track {id} is not loaded")))
    };
    let measured =
        dj_audit::score_transition(config, &job.timeline, &job.placed, &job.analyses, &mut load)
            .map_err(|e| e.to_string())?;
    Ok(MeasuredLine {
        kind: "measured".into(),
        id: job.id.clone(),
        recipe: job.recipe.clone(),
        at_unix_ms: dj_server::record::unix_ms(),
        passed: measured.scorecard.failures.is_empty(),
        measured,
    })
}

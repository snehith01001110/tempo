//! One scheduler for every heavy job in the live process (PF-07, ADR 0037).
//!
//! On an 8 GB Mac the live process cannot analyse, measure, audition and separate beside a
//! playing set all at once. Every heavy job registers here and asks at each chunk boundary
//! whether it may go on ([`Ticket::checkpoint`]). While a set plays one job runs at a time, the
//! one with the most right of way ([`JobKind`]); with nothing playing, up to the worker rule's
//! number run side by side. After an underrun everything waits 60 s; while the system reports
//! memory pressure everything but audition waits, and at critical pressure audition too (it
//! then falls back to prediction, [`Scheduler::audition_allowed`]).
//!
//! The decision is one pure function of the jobs and the conditions ([`admitted`]), so the
//! order and the pauses are tested without threads or clocks.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// A kind of heavy job, in order of right of way (first wins).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum JobKind {
    /// Rendering candidate transitions before one plays (TX-04): the plan waits on it.
    Audition,
    /// Measuring a transition that was played (FB-05).
    Measure,
    /// Analysing tracks.
    Analysis,
    /// Separating stems (ST-04).
    #[allow(dead_code)] // its ticket is not built yet
    Separation,
    /// Building the mashup map (TX-07).
    #[allow(dead_code)] // its ticket is not built yet
    MashupMap,
    /// Transcribing sung words (AN-07).
    #[allow(dead_code)] // its ticket is not built yet
    SungWords,
}

impl JobKind {
    /// What the job is doing, in words the console can show.
    pub(crate) fn words(self) -> &'static str {
        match self {
            JobKind::Audition => "Listening to the next transition",
            JobKind::Measure => "Measuring the last transition",
            JobKind::Analysis => "Analysing tracks",
            JobKind::Separation => "Separating stems",
            JobKind::MashupMap => "Matching songs for mashups",
            JobKind::SungWords => "Reading sung words",
        }
    }
}

/// The system's memory pressure (`kern.memorystatus_vm_pressure_level`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Pressure {
    /// No pressure.
    #[default]
    Normal,
    /// The system warns: memory is short.
    Warn,
    /// The system is critically short of memory.
    Critical,
}

impl Pressure {
    /// From the sysctl's value (1 normal, 2 warn, 4 critical).
    pub(crate) fn from_level(level: u64) -> Self {
        match level {
            0..=1 => Pressure::Normal,
            2 | 3 => Pressure::Warn,
            _ => Pressure::Critical,
        }
    }
}

/// How long every job waits after an underrun.
pub(crate) const UNDERRUN_PAUSE: Duration = Duration::from_secs(60);

/// How often the memory pressure is read.
pub(crate) const PRESSURE_POLL: Duration = Duration::from_secs(2);

/// A registered job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Its id (arrival order).
    pub(crate) id: u64,
    /// Its kind.
    pub(crate) kind: JobKind,
}

/// The conditions jobs run under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Conditions {
    /// A set is playing.
    pub(crate) playing: bool,
    /// Jobs that may run side by side when nothing plays (the worker rule, PF-02).
    pub(crate) parallel: usize,
    /// Until when everything waits after an underrun.
    pub(crate) paused_until: Option<Instant>,
    /// The system's memory pressure.
    pub(crate) pressure: Pressure,
}

/// Why a job is not running, or that it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Standing {
    /// It may run.
    Running,
    /// A job with more right of way (or an earlier one of its kind) holds the slot.
    Queued,
    /// Paused after an underrun.
    AfterUnderrun,
    /// Paused while memory is short.
    MemoryShort,
}

/// The jobs that may run now, by id, and why each other one waits. Pure.
pub(crate) fn admitted(jobs: &[Entry], c: &Conditions, now: Instant) -> Vec<(u64, Standing)> {
    let mut order: Vec<Entry> = jobs.to_vec();
    order.sort_by_key(|e| (e.kind, e.id));
    let capacity = if c.playing { 1 } else { c.parallel.max(1) };
    let mut free = capacity;
    order
        .iter()
        .map(|e| {
            let standing = if c.paused_until.is_some_and(|t| now < t) {
                Standing::AfterUnderrun
            } else if c.pressure == Pressure::Critical
                || (c.pressure == Pressure::Warn && e.kind != JobKind::Audition)
            {
                Standing::MemoryShort
            } else if free > 0 {
                free -= 1;
                Standing::Running
            } else {
                Standing::Queued
            };
            (e.id, standing)
        })
        .collect()
}

/// One line of the status: a heavy job and what it is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct JobLine {
    /// Its kind.
    pub(crate) kind: JobKind,
    /// Running, or why it waits.
    pub(crate) standing: Standing,
}

#[derive(Debug)]
struct State {
    jobs: Vec<Entry>,
    conditions: Conditions,
    next_id: u64,
}

/// The scheduler, shared by every heavy job of a live process.
#[derive(Clone, Debug)]
pub(crate) struct Scheduler {
    inner: Arc<(Mutex<State>, Condvar)>,
}

impl Scheduler {
    /// A scheduler letting `parallel` jobs run side by side while nothing plays.
    pub(crate) fn new(parallel: usize) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(State {
                    jobs: Vec::new(),
                    conditions: Conditions {
                        playing: false,
                        parallel,
                        paused_until: None,
                        pressure: Pressure::Normal,
                    },
                    next_id: 0,
                }),
                Condvar::new(),
            )),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A job that panicked while holding the lock leaves the state as valid as before.
        self.inner
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn changed(&self) {
        self.inner.1.notify_all();
    }

    /// Registers a job; it runs from its first [`Ticket::checkpoint`].
    pub(crate) fn register(&self, kind: JobKind) -> Ticket {
        let mut s = self.lock();
        let id = s.next_id;
        s.next_id += 1;
        s.jobs.push(Entry { id, kind });
        drop(s);
        self.changed();
        Ticket {
            scheduler: self.clone(),
            id,
        }
    }

    /// Whether a set is playing.
    pub(crate) fn set_playing(&self, playing: bool) {
        self.lock().conditions.playing = playing;
        self.changed();
    }

    /// Whether a set is playing.
    pub(crate) fn is_playing(&self) -> bool {
        self.lock().conditions.playing
    }

    /// An underrun happened at `now`: every job waits [`UNDERRUN_PAUSE`].
    pub(crate) fn underrun(&self, now: Instant) {
        self.lock().conditions.paused_until = Some(now + UNDERRUN_PAUSE);
        self.changed();
    }

    /// The system's memory pressure changed.
    pub(crate) fn set_pressure(&self, pressure: Pressure) {
        let mut s = self.lock();
        if s.conditions.pressure != pressure {
            s.conditions.pressure = pressure;
            drop(s);
            self.changed();
        }
    }

    /// Whether audition may be asked for now; when not, the planner uses prediction alone.
    #[allow(dead_code)] // audition (TX-04) is built by another lane
    pub(crate) fn audition_allowed(&self, now: Instant) -> bool {
        let s = self.lock();
        s.conditions.pressure != Pressure::Critical
            && s.conditions.paused_until.is_none_or(|t| now >= t)
    }

    /// Every registered job and its standing, in order of right of way.
    pub(crate) fn status(&self, now: Instant) -> Vec<JobLine> {
        let s = self.lock();
        admitted(&s.jobs, &s.conditions, now)
            .into_iter()
            .filter_map(|(id, standing)| {
                s.jobs.iter().find(|e| e.id == id).map(|e| JobLine {
                    kind: e.kind,
                    standing,
                })
            })
            .collect()
    }

    fn standing(&self, s: &State, id: u64, now: Instant) -> Standing {
        admitted(&s.jobs, &s.conditions, now)
            .into_iter()
            .find(|(i, _)| *i == id)
            .map_or(Standing::Queued, |(_, st)| st)
    }

    /// Starts the thread that reads the system's memory pressure every
    /// [`PRESSURE_POLL`]; it ends with the process.
    pub(crate) fn watch_pressure(&self) {
        let me = self.clone();
        let _ = std::thread::Builder::new()
            .name("dj-pressure".into())
            .spawn(move || {
                loop {
                    if let Some(level) = crate::ffi::memory_pressure_level() {
                        me.set_pressure(Pressure::from_level(level));
                    }
                    std::thread::sleep(PRESSURE_POLL);
                }
            });
    }
}

/// A registered job's handle; dropping it removes the job.
#[derive(Debug)]
pub(crate) struct Ticket {
    scheduler: Scheduler,
    id: u64,
}

impl Ticket {
    /// Whether the job may run now (without waiting).
    pub(crate) fn may_run(&self) -> bool {
        let s = self.scheduler.lock();
        self.scheduler.standing(&s, self.id, Instant::now()) == Standing::Running
    }

    /// Waits until the job may run. Call it before the job's first chunk and between chunks:
    /// a job with more right of way, an underrun or memory pressure holds it here.
    #[cfg(test)]
    pub(crate) fn checkpoint(&self) {
        self.checkpoint_unless(&std::sync::atomic::AtomicBool::new(false));
    }

    /// As [`Ticket::checkpoint`], but gives up when `stop` is set (checked at least every
    /// 500 ms). Returns whether the job may run.
    pub(crate) fn checkpoint_unless(&self, stop: &std::sync::atomic::AtomicBool) -> bool {
        let mut s = self.scheduler.lock();
        loop {
            if self.scheduler.standing(&s, self.id, Instant::now()) == Standing::Running {
                return true;
            }
            if stop.load(std::sync::atomic::Ordering::Acquire) {
                return false;
            }
            // Pauses end by the clock, so wake now and then even with no notification.
            s = match self
                .scheduler
                .inner
                .1
                .wait_timeout(s, Duration::from_millis(500))
            {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
    }
}

impl Drop for Ticket {
    fn drop(&mut self) {
        self.scheduler.lock().jobs.retain(|e| e.id != self.id);
        self.scheduler.changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conditions(playing: bool) -> Conditions {
        Conditions {
            playing,
            parallel: 4,
            paused_until: None,
            pressure: Pressure::Normal,
        }
    }

    fn running(jobs: &[Entry], c: &Conditions, now: Instant) -> Vec<u64> {
        admitted(jobs, c, now)
            .into_iter()
            .filter(|(_, s)| *s == Standing::Running)
            .map(|(id, _)| id)
            .collect()
    }

    fn e(id: u64, kind: JobKind) -> Entry {
        Entry { id, kind }
    }

    #[test]
    fn while_a_set_plays_one_job_runs_by_right_of_way() {
        let now = Instant::now();
        let c = conditions(true);
        // Analysis arrives first and runs.
        let mut jobs = vec![e(0, JobKind::Analysis)];
        assert_eq!(running(&jobs, &c, now), vec![0]);
        // Separation arrives: it waits behind analysis.
        jobs.push(e(1, JobKind::Separation));
        assert_eq!(running(&jobs, &c, now), vec![0]);
        // A measurement arrives: it has more right of way, so analysis yields at its next
        // chunk boundary and the measurement runs.
        jobs.push(e(2, JobKind::Measure));
        assert_eq!(running(&jobs, &c, now), vec![2]);
        // Audition arrives: first of all.
        jobs.push(e(3, JobKind::Audition));
        assert_eq!(running(&jobs, &c, now), vec![3]);
        let order: Vec<u64> = admitted(&jobs, &c, now).into_iter().map(|x| x.0).collect();
        assert_eq!(order, vec![3, 2, 0, 1]);
        // Audition and the measurement end: analysis resumes, separation still waits.
        jobs.retain(|j| j.id != 3 && j.id != 2);
        assert_eq!(running(&jobs, &c, now), vec![0]);
        // Two jobs of one kind run in arrival order.
        jobs.push(e(4, JobKind::Analysis));
        assert_eq!(running(&jobs, &c, now), vec![0]);
    }

    #[test]
    fn with_nothing_playing_jobs_run_side_by_side_up_to_the_worker_rule() {
        let now = Instant::now();
        let c = conditions(false);
        let jobs: Vec<Entry> = (0..6).map(|i| e(i, JobKind::Analysis)).collect();
        assert_eq!(running(&jobs, &c, now), vec![0, 1, 2, 3]);
        let st = admitted(&jobs, &c, now);
        assert_eq!(st[4].1, Standing::Queued);
    }

    #[test]
    fn an_underrun_pauses_everything_for_a_minute() {
        let now = Instant::now();
        let mut c = conditions(true);
        c.paused_until = Some(now + UNDERRUN_PAUSE);
        let jobs = vec![e(0, JobKind::Audition), e(1, JobKind::Analysis)];
        assert!(running(&jobs, &c, now).is_empty());
        assert!(
            admitted(&jobs, &c, now + Duration::from_secs(59))
                .iter()
                .all(|(_, s)| *s == Standing::AfterUnderrun)
        );
        assert_eq!(
            running(&jobs, &c, now + Duration::from_secs(60)),
            vec![0],
            "after 60 s the job with most right of way runs again"
        );
    }

    #[test]
    fn memory_pressure_pauses_all_but_audition_then_audition_too() {
        let now = Instant::now();
        let mut c = conditions(false);
        let jobs = vec![
            e(0, JobKind::Analysis),
            e(1, JobKind::Audition),
            e(2, JobKind::Measure),
        ];
        c.pressure = Pressure::Warn;
        assert_eq!(running(&jobs, &c, now), vec![1]);
        let st = admitted(&jobs, &c, now);
        assert!(
            st.iter()
                .filter(|x| x.0 != 1)
                .all(|x| x.1 == Standing::MemoryShort)
        );
        c.pressure = Pressure::Critical;
        assert!(running(&jobs, &c, now).is_empty());
        c.pressure = Pressure::Normal;
        assert_eq!(running(&jobs, &c, now), vec![1, 2, 0]);
        assert_eq!(Pressure::from_level(1), Pressure::Normal);
        assert_eq!(Pressure::from_level(2), Pressure::Warn);
        assert_eq!(Pressure::from_level(4), Pressure::Critical);
    }

    #[test]
    fn tickets_wait_at_checkpoints_and_resume_in_order() {
        let s = Scheduler::new(4);
        s.set_playing(true);
        let analysis = s.register(JobKind::Analysis);
        analysis.checkpoint(); // alone: runs at once
        let measure = s.register(JobKind::Measure);
        assert!(!analysis.may_run(), "the measurement has more right of way");
        assert!(measure.may_run());
        let words: Vec<_> = s
            .status(Instant::now())
            .iter()
            .map(|l| (l.kind, l.standing))
            .collect();
        assert_eq!(
            words,
            vec![
                (JobKind::Measure, Standing::Running),
                (JobKind::Analysis, Standing::Queued)
            ]
        );
        // Analysis waits at its checkpoint until the measurement is done.
        let waiter = std::thread::spawn(move || {
            analysis.checkpoint();
            analysis
        });
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waiter.is_finished());
        drop(measure);
        let analysis = waiter.join().unwrap_or_else(|_| panic!("waiter panicked"));
        assert!(analysis.may_run());
        // Critical pressure: audition falls back to prediction.
        assert!(s.audition_allowed(Instant::now()));
        s.set_pressure(Pressure::Critical);
        assert!(!s.audition_allowed(Instant::now()));
        assert!(!analysis.may_run());
        s.set_pressure(Pressure::Normal);
        s.underrun(Instant::now());
        assert!(!s.audition_allowed(Instant::now()));
        assert!(!analysis.may_run());
    }

    #[test]
    fn a_waiting_job_gives_up_when_stopped_and_runs_when_the_other_leaves() {
        let jobs = Scheduler::new(4);
        jobs.set_playing(true);
        let measuring = jobs.register(JobKind::Measure);
        let analysis = jobs.register(JobKind::Analysis);
        assert!(measuring.may_run());
        assert!(!analysis.may_run());
        let stop = std::sync::atomic::AtomicBool::new(true);
        assert!(!analysis.checkpoint_unless(&stop));
        drop(measuring);
        assert!(analysis.may_run());
        analysis.checkpoint();
    }
}

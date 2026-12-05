//! A set's pool of tracks, growing as their analysis finishes (PF-03, ADR 0037).
//!
//! When a folder is chosen its analysis runs on one thread (in worker processes) and this
//! watcher on another. The watcher waits until the folder's first tracks are analysed and hands
//! them over to start the set; then it hands over every track whose analysis finishes later,
//! and every track whose file leaves the folder. It reads the library database only, never
//! the analysis threads' state, and it never runs on the control loop.
//!
//! The tracks a set starts with are fixed by the library, not by timing: those analysed before
//! the folder was chosen, and the first `library.start_after_tracks` of the rest in path order
//! (the order they are analysed in). So a folder's first set is the same every time. Everything
//! later is an input the session logs ([`dj_server::CommandKind::Library`]).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_library::{FolderTrack, JobState, Library};

use crate::analyze::Queued;
use crate::library::{Tracks, playable_stored};

/// How often the watcher reads the library while the set waits to start.
const WAIT_POLL: Duration = Duration::from_millis(500);
/// How often it looks for tracks that joined or left once the set plays.
const ARRIVAL_POLL: Duration = Duration::from_secs(2);
/// Seconds one worker takes for one track, until this machine has measured it: about what
/// the development Mac took with every worker busy (PF-02: 6.2 tracks a minute with 9).
const DEFAULT_SECONDS_PER_TRACK: f64 = 90.0;
/// Where the library keeps what this machine measured, for the next estimate.
const SECONDS_PER_TRACK_KEY: &str = "analysis_seconds_per_track";

/// What the watcher tells the supervisor.
pub(crate) enum PoolEvent {
    /// Where analysis stands.
    Progress(Progress),
    /// The first tracks are analysed: start the set with these.
    Start(Tracks),
    /// The pool changed while the set plays: tracks that joined (analysed, or back in the
    /// folder) and tracks whose files left it.
    Changed {
        /// Tracks that joined.
        added: Tracks,
        /// Tracks that left.
        removed: Vec<TrackId>,
    },
    /// The set cannot start.
    Failed(String),
}

/// Where analysis of the folder stands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Progress {
    /// Tracks of the folder still to analyse.
    pub(crate) pending: u32,
    /// Before the set starts: tracks still to analyse before it does.
    pub(crate) needed: Option<u32>,
    /// Before the set starts: about how many seconds until it does, once there is anything to
    /// estimate from.
    pub(crate) eta_s: Option<f64>,
}

/// What the watcher needs.
pub(crate) struct WatchArgs {
    /// The folder (canonical).
    pub(crate) folder: PathBuf,
    /// The library database.
    pub(crate) db: PathBuf,
    /// The configuration (`library.start_after_tracks`, the engine's sample rate).
    pub(crate) config: Config,
    /// Analysis workers running while the set waits (for the estimate).
    pub(crate) workers: usize,
    /// A track the set must start with: the one a resumed set resumes.
    pub(crate) must_have: Option<TrackId>,
    /// A track named to open the set with (file name or its start), if any.
    pub(crate) first: Option<String>,
    /// The models folder (which separator's stems layers fill the analyses).
    pub(crate) models: PathBuf,
}

/// A running watcher. Dropping it stops the thread.
pub(crate) struct Watch {
    /// What it reports.
    pub(crate) events: Receiver<PoolEvent>,
    /// Given to every analysis run of the folder, which says what it queued.
    pub(crate) queued: Sender<Queued>,
    /// Set while an analysis run of the folder is going: with none, the set starts with what
    /// is analysed even if fewer than the first tracks are.
    pub(crate) analysing: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Starts watching `args.folder`.
pub(crate) fn watch(args: WatchArgs) -> anyhow::Result<Watch> {
    let (events_tx, events) = mpsc::channel();
    let (queued, queued_rx) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let analysing = Arc::new(AtomicBool::new(true));
    let watcher = Watcher {
        args,
        events: events_tx,
        queued: queued_rx,
        stop: Arc::clone(&stop),
        analysing: Arc::clone(&analysing),
    };
    std::thread::Builder::new()
        .name("dj-pool".into())
        .spawn(move || {
            if let Err(e) = watcher.run() {
                let _ = watcher.events.send(PoolEvent::Failed(format!("{e:#}")));
            }
        })?;
    Ok(Watch {
        events,
        queued,
        analysing,
        stop,
    })
}

struct Watcher {
    args: WatchArgs,
    events: Sender<PoolEvent>,
    queued: Receiver<Queued>,
    stop: Arc<AtomicBool>,
    analysing: Arc<AtomicBool>,
}

impl Watcher {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn send(&self, e: PoolEvent) -> bool {
        self.events.send(e).is_ok()
    }

    fn run(&self) -> anyhow::Result<()> {
        // What the folder's analysis queued, once it has.
        let first = loop {
            if self.stopped() {
                return Ok(());
            }
            match self.queued.recv_timeout(WAIT_POLL) {
                Ok(q) => break q,
                Err(RecvTimeoutError::Timeout) => {}
                // The supervisor reports why analysis ended.
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        };
        let mut lib = Library::open(&self.args.db)?;
        // Every track's analysis stays in the library; the set reads it when needed (PF-06).
        let stored = Arc::new(crate::stored::StoredAnalyses::new(
            &self.args.config,
            &self.args.models,
            &self.args.db,
        ));
        let Some((start, mut tried)) = self.wait_for_start(&mut lib, &first, &stored)? else {
            return Ok(());
        };
        let mut key = first.key;
        let mut pooled: BTreeSet<TrackId> = start.plan.iter().map(|t| t.id).collect();
        if !self.send(PoolEvent::Start(start)) {
            return Ok(());
        }
        // Then every track that joins or leaves.
        while !self.stopped() {
            std::thread::sleep(ARRIVAL_POLL);
            while let Ok(q) = self.queued.try_recv() {
                key = q.key;
            }
            let folder = lib.folder_tracks(&self.args.folder)?;
            let present: BTreeSet<TrackId> = folder.iter().map(|t| t.track_id).collect();
            let removed: Vec<TrackId> = pooled.difference(&present).copied().collect();
            for t in &removed {
                pooled.remove(t);
                tried.remove(t);
            }
            let new: Vec<&FolderTrack> = folder
                .iter()
                .filter(|t| t.ready(&key) && !tried.contains(&t.track_id))
                .collect();
            tried.extend(new.iter().map(|t| t.track_id));
            let added = load(&lib, &new, &self.args.config, &stored)?;
            pooled.extend(added.plan.iter().map(|t| t.id));
            let progress = Progress {
                pending: pending(&folder),
                needed: None,
                eta_s: None,
            };
            if !self.send(PoolEvent::Progress(progress)) {
                return Ok(());
            }
            if (!added.plan.is_empty() || !removed.is_empty())
                && !self.send(PoolEvent::Changed { added, removed })
            {
                return Ok(());
            }
        }
        Ok(())
    }

    /// Waits until the tracks the set starts with are analysed, reporting progress, and loads
    /// them, with every track it tried (a failed track whose file cannot be read is tried once).
    /// `None` when stopped.
    fn wait_for_start(
        &self,
        lib: &mut Library,
        q: &Queued,
        stored: &Arc<crate::stored::StoredAnalyses>,
    ) -> anyhow::Result<Option<(Tracks, BTreeSet<TrackId>)>> {
        let folder = lib.folder_tracks(&self.args.folder)?;
        let queued: BTreeSet<TrackId> = q.tracks.iter().copied().collect();
        let earlier: BTreeSet<TrackId> = folder
            .iter()
            .filter(|t| !queued.contains(&t.track_id) && t.ready(&q.key))
            .map(|t| t.track_id)
            .collect();
        let want =
            (self.args.config.library.start_after_tracks as usize).saturating_sub(earlier.len());
        let mut wait_for: Vec<TrackId> = q.tracks.iter().take(want).copied().collect();
        let named = self.args.first.as_deref().and_then(|f| find(&folder, f));
        for t in self.args.must_have.into_iter().chain(named) {
            if queued.contains(&t) && !wait_for.contains(&t) {
                wait_for.push(t);
            }
        }
        let start: BTreeSet<TrackId> = earlier.iter().chain(&wait_for).copied().collect();
        let workers = self.args.workers.clamp(1, q.tracks.len().max(1));
        let prior = lib
            .meta(SECONDS_PER_TRACK_KEY)?
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(DEFAULT_SECONDS_PER_TRACK);
        let began = Instant::now();
        let (mut done, mut last_done) = (0usize, began);
        loop {
            if self.stopped() {
                return Ok(None);
            }
            let folder = lib.folder_tracks(&self.args.folder)?;
            let ready: BTreeSet<TrackId> = folder
                .iter()
                .filter(|t| t.ready(&q.key))
                .map(|t| t.track_id)
                .collect();
            let needed = wait_for.iter().filter(|t| !ready.contains(t)).count();
            let finished = q.tracks.iter().filter(|t| ready.contains(t)).count();
            if finished > done {
                done = finished;
                last_done = Instant::now();
            }
            // Seconds one worker takes for one track: measured in this run once a track is
            // done, else what this machine measured before.
            let per_track = if done > 0 {
                began.elapsed().as_secs_f64() * workers as f64 / done as f64
            } else {
                prior
            };
            if needed == 0 || !self.analysing.load(Ordering::Acquire) {
                if done > 0 {
                    let _ = lib.set_meta(SECONDS_PER_TRACK_KEY, &format!("{per_track:.1}"));
                }
                let rows: Vec<&FolderTrack> = folder
                    .iter()
                    .filter(|t| start.contains(&t.track_id) && ready.contains(&t.track_id))
                    .collect();
                let tracks = load(lib, &rows, &self.args.config, stored)?;
                if tracks.plan.is_empty() {
                    anyhow::bail!("no playable tracks under {}", self.args.folder.display());
                }
                let tried = rows.iter().map(|t| t.track_id).collect();
                return Ok(Some((tracks, tried)));
            }
            let rounds = needed.div_ceil(workers) as f64;
            let eta = (rounds * per_track - last_done.elapsed().as_secs_f64()).max(0.0);
            let progress = Progress {
                pending: pending(&folder),
                needed: Some(needed as u32),
                eta_s: Some(eta.round()),
            };
            if !self.send(PoolEvent::Progress(progress)) {
                return Ok(None);
            }
            std::thread::sleep(WAIT_POLL);
        }
    }
}

/// Tracks of the folder whose analysis is queued or running.
fn pending(folder: &[FolderTrack]) -> u32 {
    folder
        .iter()
        .filter(|t| matches!(t.job, Some(JobState::Queued | JobState::Running)))
        .count() as u32
}

/// The track whose file name starts with `query` (case-insensitive), if exactly one does (as
/// [`Tracks::find`]).
fn find(folder: &[FolderTrack], query: &str) -> Option<TrackId> {
    let paths = folder
        .iter()
        .map(|t| (t.track_id, t.path.clone()))
        .collect();
    let names = Tracks {
        plan: Vec::new(),
        paths,
        meta: std::collections::HashMap::new(),
        vocal_lines: std::collections::HashMap::new(),
        vocal_sources: std::collections::HashMap::new(),
        mashups: Vec::new(),
        mashup_work: crate::mashup::MapWork::default(),
        stored: None,
    };
    names.find(query).ok()
}

/// The playable tracks among `rows`, with their stored summaries; their analyses are read
/// from `stored` when needed (PF-06).
fn load(
    lib: &Library,
    rows: &[&FolderTrack],
    config: &Config,
    stored: &Arc<crate::stored::StoredAnalyses>,
) -> anyhow::Result<Tracks> {
    let mut with = Vec::new();
    for t in rows {
        if let Some(summary) = lib.summary(t.track_id)? {
            with.push((t.track_id, t.path.clone(), summary));
        }
    }
    Ok(playable_stored(with, config, stored))
}

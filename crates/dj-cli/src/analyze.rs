//! `dj analyze` (orchestrator) and `dj analyze-worker` (child process).

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_analysis::decode::file_decoder;
use dj_analysis::{ANALYZER_VERSION, Analyzer};
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::decode::Decoder;
use dj_library::{CacheKeyParts, Library};

/// Arguments shared by the orchestrator and the worker.
#[derive(Debug, Clone, Args)]
pub(crate) struct Common {
    /// Library database (default: $DJ_HOME/library.sqlite).
    #[arg(long)]
    pub(crate) db: Option<PathBuf>,
    /// Configuration file (TOML). Defaults apply to anything it leaves out.
    #[arg(long)]
    pub(crate) config: Option<PathBuf>,
    /// Model directory (default: $DJ_MODELS_DIR, else $DJ_HOME/models).
    #[arg(long)]
    pub(crate) models: Option<PathBuf>,
}

/// `dj analyze`.
#[derive(Debug, Args)]
pub(crate) struct AnalyzeArgs {
    /// Folder of audio files.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Worker processes (default: from config, 0 there means half the cores).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Also write a report (markdown, JSON and click-overlay WAVs) to this folder.
    #[arg(long)]
    pub(crate) report: Option<PathBuf>,
    /// Run the workers at background priority, as while a set plays; otherwise they run at
    /// utility priority (ADR 0037).
    #[arg(long)]
    pub(crate) background: bool,
    /// The live process's scheduler of heavy jobs, when analysis runs inside it (PF-07): the
    /// workers wait (stopped) while a job with more right of way runs, after an underrun and
    /// while memory is short.
    #[arg(skip)]
    pub(crate) jobs: Option<crate::jobs::Scheduler>,
    /// Told what was queued, once it is (PF-03): the live process starts a set on the first
    /// tracks and needs to know which are still to come.
    #[arg(skip)]
    pub(crate) queued: Option<std::sync::mpsc::Sender<Queued>>,
    /// Set to stop the run soon: its workers are stopped and the tracks they were on are
    /// queued again, without counting an attempt (another folder was chosen).
    #[arg(skip)]
    pub(crate) cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// The live process's opening (ADR 0037): the first `tracks` of the folder (counting those
    /// already analysed) are analysed by at most `workers` wide workers at utility priority,
    /// whether or not a set plays. `None` for `dj analyze` and the commands built on it.
    #[arg(skip)]
    pub(crate) opening: Option<Opening>,
}

/// How the live process opens a folder (see [`AnalyzeArgs::opening`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Opening {
    /// Tracks of the folder the opening lasts for (`library.opening_tracks`).
    pub(crate) tracks: usize,
    /// Workers during it (`library.start_after_tracks`, at most [`OPENING_WORKERS_MAX`]).
    pub(crate) workers: usize,
}

/// The most workers the opening runs: two take at most 1.4 GB, inside the 1.5 GB analysis may
/// take while a set plays (PF-02), and the opening goes on once the set plays.
pub(crate) const OPENING_WORKERS_MAX: usize = 2;

impl Opening {
    /// The opening `config` asks for.
    pub(crate) fn of(config: &dj_core::config::LibraryConfig) -> Self {
        Self {
            tracks: config.opening_tracks.max(config.start_after_tracks) as usize,
            workers: (config.start_after_tracks as usize).clamp(1, OPENING_WORKERS_MAX),
        }
    }
}

/// What a run queued for analysis.
#[derive(Clone, Debug)]
pub(crate) struct Queued {
    /// The cache key analyses are stored under in this run.
    pub(crate) key: String,
    /// Tracks of the folder queued or running, in path order (the order they are analysed in).
    pub(crate) tracks: Vec<dj_core::ids::TrackId>,
}

/// `dj analyze-worker`.
#[derive(Debug, Args)]
pub(crate) struct WorkerArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// Identifier the orchestrator tracks this worker by.
    #[arg(long)]
    pub(crate) worker_id: u32,
    /// Background priority (a set is playing) instead of utility.
    #[arg(long)]
    pub(crate) background: bool,
    /// Instead of claiming jobs: ask Apple's analysis (ST-06) for every track of this folder
    /// that has an analysis under the current setup and no answer stored yet, then leave.
    #[arg(long)]
    pub(crate) system_activity_for: Option<PathBuf>,
    /// The process that started this worker, holding the other end of its standard input:
    /// the worker leaves as soon as that process is gone or closes the pipe (ADR 0055).
    #[arg(long)]
    pub(crate) parent: Option<u32>,
}

/// The analysis workers this process has running, and whether it is ending them
/// ([`end_workers`]). A worker is signalled only while registered, and unregistered only in
/// the same lock as it is waited for, so a pid signalled never names another process.
struct Registry {
    ending: bool,
    pids: Vec<u32>,
}

static WORKERS: std::sync::Mutex<Registry> = std::sync::Mutex::new(Registry {
    ending: false,
    pids: Vec::new(),
});

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    WORKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Whether [`end_workers`] was called: no worker starts any more.
fn ending() -> bool {
    registry().ending
}

/// Ends every analysis worker of this process (a normal shutdown, or the app gone): no new one
/// starts, each one running is asked to end (SIGCONT, then SIGTERM) and puts the track it was
/// on back in the queue, and the run that started them stops. Waits up to `wait` for them to
/// be gone. Not real-time code: called by the control loop and the stdin watch only.
pub(crate) fn end_workers(wait: Duration) {
    {
        let mut r = registry();
        r.ending = true;
        for &pid in &r.pids {
            crate::ffi::end_process(pid);
        }
    }
    let started = Instant::now();
    while !registry().pids.is_empty() && started.elapsed() < wait {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How long a worker asked to end (SIGTERM) has before it is killed: it leaves within
/// [`WATCH_EVERY`] when it can run at all.
const END_GRACE: Duration = Duration::from_secs(2);

/// How often a worker checks whether it should leave (see [`watch_for_the_end`]).
const WATCH_EVERY: Duration = Duration::from_millis(100);

/// An analysis worker process. Its standard input is a pipe whose other end only this process
/// holds, and it runs in a process group of its own (ADR 0055).
struct Worker {
    id: u32,
    child: Child,
    reaped: bool,
}

impl Worker {
    /// Starts `cmd` and registers it (at once asking it to end if [`end_workers`] was called).
    fn start(cmd: &mut Command, id: u32) -> anyhow::Result<Self> {
        let mut r = registry();
        let child = cmd.spawn().context("starting an analysis worker")?;
        r.pids.push(child.id());
        if r.ending {
            crate::ffi::end_process(child.id());
        }
        Ok(Self {
            id,
            child,
            reaped: false,
        })
    }

    fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Its exit status once it has exited; it is then waited for and unregistered.
    fn exited(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        let mut r = registry();
        let status = self.child.try_wait()?;
        if status.is_some() {
            self.reaped = true;
            let pid = self.pid();
            r.pids.retain(|&p| p != pid);
        }
        Ok(status)
    }
}

/// The workers of one run. Dropped (the run ends, returns early or fails), each one still
/// running is asked to end, given [`END_GRACE`], then killed, and waited for.
#[derive(Default)]
struct Pool(Vec<Worker>);

impl Pool {
    /// Asks every worker to end and waits for them (see [`Pool`]).
    fn end_all(&mut self) {
        {
            let _r = registry();
            for w in self.0.iter().filter(|w| !w.reaped) {
                crate::ffi::end_process(w.pid());
            }
        }
        let started = Instant::now();
        loop {
            let mut left = false;
            for w in self.0.iter_mut().filter(|w| !w.reaped) {
                left |= !matches!(w.exited(), Ok(Some(_)) | Err(_));
            }
            if !left || started.elapsed() >= END_GRACE {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut r = registry();
        for w in self.0.iter_mut().filter(|w| !w.reaped) {
            let _ = w.child.kill();
            let _ = w.child.wait();
            w.reaped = true;
            let pid = w.pid();
            r.pids.retain(|&p| p != pid);
        }
        drop(r);
        self.0.clear();
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.end_all();
    }
}

/// The command that starts an analysis worker: `dj analyze-worker` on `db`, with this
/// process's pid and a pipe on its standard input (it leaves when either is gone), in a
/// process group of its own (if it is stopped when this process dies, the system wakes it with
/// SIGHUP and SIGCONT, as a group left without its parent).
fn worker_command(exe: &Path, common: &Common, db: &Path, background: bool) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(exe);
    cmd.arg("analyze-worker");
    if background {
        cmd.arg("--background");
    }
    cmd.arg("--db").arg(db);
    if let Some(c) = &common.config {
        cmd.arg("--config").arg(c);
    }
    if let Some(m) = &common.models {
        cmd.arg("--models").arg(m);
    }
    cmd.arg("--parent")
        .arg(std::process::id().to_string())
        .stdin(Stdio::piped())
        .process_group(0);
    cmd
}

/// Loads the configuration file, or the defaults.
pub(crate) fn load_config(path: Option<&Path>) -> anyhow::Result<Config> {
    match path {
        Some(p) => {
            let text =
                std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display()))?;
            Config::from_toml_str(&text).with_context(|| format!("loading {}", p.display()))
        }
        None => Ok(Config::default()),
    }
}

/// Everything that identifies the current analysis setup.
pub(crate) fn cache_key(
    analyzer: &Analyzer,
    decoder: &dyn Decoder,
) -> anyhow::Result<CacheKeyParts> {
    Ok(CacheKeyParts {
        analyzer_version: ANALYZER_VERSION,
        config_fingerprint: analyzer.config().fingerprint()?,
        decoder: decoder.id().to_owned(),
        beat_tracker: analyzer.beat_tracker_id(),
        key_detector: analyzer.key_detector_id(),
    })
}

/// Version of how raw beat-model output is produced from a file (decoding, the mono mix,
/// resampling). Bump it when that changes, so cached outputs are not reused.
const MODEL_OUTPUT_VERSION: u32 = 1;

/// The key a beat model's cached output is stored under: the model's identity, the analysis
/// sample rate it ran at, [`MODEL_OUTPUT_VERSION`], and the decoder of the file when it is not
/// symphonia (the system's decoder changes with the system, ADR 0039; outputs stored before
/// keep their keys).
fn model_key(tracker: &str, config: &dj_core::config::Config, decoder: &str) -> String {
    let key = format!(
        "{tracker}@{}:v{MODEL_OUTPUT_VERSION}",
        config.analysis.sample_rate_hz
    );
    if decoder == dj_analysis::decode::SymphoniaDecoder::ID {
        key
    } else {
        format!("{key}:{decoder}")
    }
}

/// Most workers that may crash and be replaced in one run before giving up.
const MAX_RESTARTS: usize = 16;

/// A worker whose footprint is above this between tracks exits, and the supervisor starts a
/// fresh one: half the worker budget, so the next track's peak cannot carry the last one's.
const RECYCLE_ABOVE_BYTES: u64 = dj_core::config::WORKER_MEMORY_BYTES / 2;

#[allow(clippy::print_stdout)] // progress for the operator
pub(crate) fn run(args: AnalyzeArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = file_decoder().clone();
    let analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
    // One analysis per library (GW-06): a second one would queue the first one's jobs again.
    let Some(_lock) = analysis_lock(&db, args.jobs.is_some(), args.cancel.as_deref())? else {
        return Ok(ExitCode::FAILURE);
    };

    let accept = |p: &Path| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| decoder.handles_extension(&e.to_ascii_lowercase()))
    };
    let scan = lib
        .scan(&args.dir, &accept)
        .with_context(|| format!("scanning {}", args.dir.display()))?;
    let max_attempts = config.library.max_attempts;
    // Jobs left running by a previous run that died are recovered first.
    lib.recover_orphans(&[], max_attempts, &key)?;
    let queued = lib.enqueue_stale(&key, &args.dir)?;
    if let Some(tx) = &args.queued {
        let tracks = lib
            .folder_tracks(&args.dir)?
            .into_iter()
            .filter(|t| {
                matches!(
                    t.job,
                    Some(dj_library::JobState::Queued | dj_library::JobState::Running)
                )
            })
            .map(|t| t.track_id)
            .collect();
        let _ = tx.send(Queued {
            key: key.key(),
            tracks,
        });
    }
    println!(
        "{} audio files, {} tracks ({} newly hashed); {} to analyze with {}",
        scan.files, scan.tracks, scan.hashed, queued, key.beat_tracker
    );

    let counts = lib.job_counts()?;
    let pending = counts.queued;
    // Tracks of the opening still to analyse: those analysed before do not count again.
    let opening = match args.opening {
        Some(o) => {
            let analysed = lib
                .folder_tracks(&args.dir)?
                .iter()
                .filter(|t| t.ready(&key.key()))
                .count();
            Some(Opening {
                tracks: o.tracks.saturating_sub(analysed),
                ..o
            })
        }
        None => None,
    };
    if pending > 0 {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        let workers = args
            .workers
            .unwrap_or_else(|| {
                config
                    .library
                    .workers_for(cores, crate::ffi::physical_memory())
            })
            .clamp(1, pending);
        supervise(
            &args.common,
            &db,
            Workers {
                count: workers,
                background: args.background,
                jobs: args.jobs.clone(),
                cancel: args.cancel.clone().unwrap_or_default(),
                opening,
                queued_at_start: pending + counts.running,
            },
            &mut lib,
            max_attempts,
            &key,
        )?;
    }

    backfill_system_activity(&args, &db, &mut lib, &key)?;

    let counts = lib.job_counts()?;
    // Counted in the database: the caller (`dj play`, `dj serve`) reads the analyses it needs
    // itself, so they are not read twice at every start (PF-06).
    let outcomes = lib.outcome_counts()?;
    println!(
        "library: {} analyzed, {} failed for good (playable with a plain crossfade), {} still queued",
        outcomes.complete, outcomes.failed, counts.queued
    );
    if let Some(dir) = &args.report {
        crate::report::write(&lib.tracks()?, dir, &config, &models)?;
        println!("report written to {}", dir.display());
    }
    Ok(if counts.queued > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// The file whose lock says a process is analysing the library at `db`.
fn lock_path(db: &Path) -> PathBuf {
    let mut name = db.as_os_str().to_owned();
    name.push(".analysis.lock");
    PathBuf::from(name)
}

/// Takes the library's analysis lock (an advisory lock on a file beside the database, held
/// until the returned file is dropped, and released by the system if the process dies). Held
/// by another process: the live process (`wait`) waits for it, giving up with `None` when
/// `cancel` is set; `dj analyze` and the commands built on it stop with a message that says
/// which process holds it.
fn analysis_lock(
    db: &Path,
    wait: bool,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> anyhow::Result<Option<std::fs::File>> {
    use std::io::{Read, Seek, Write};
    let path = lock_path(db);
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut told = false;
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(std::fs::TryLockError::WouldBlock) => {
                let mut holder = String::new();
                let _ = file.read_to_string(&mut holder);
                let _ = file.rewind();
                let holder = holder.trim();
                let who = if holder.is_empty() {
                    "another dj process".to_owned()
                } else {
                    format!("another dj process (pid {holder})")
                };
                if !wait {
                    anyhow::bail!(
                        "{who} is analysing the library {}; wait for it to finish, or stop it",
                        db.display()
                    );
                }
                if !told {
                    tracing::warn!("{who} is analysing the library; waiting for it");
                    told = true;
                }
                if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire)) {
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(500));
            }
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        }
    }
    file.set_len(0)?;
    write!(file, "{}", std::process::id())?;
    file.flush()?;
    Ok(Some(file))
}

/// How many workers, at which priority, and under which scheduler.
struct Workers {
    count: usize,
    /// Background priority (a set is playing), else utility.
    background: bool,
    /// The live process's scheduler, if any.
    jobs: Option<crate::jobs::Scheduler>,
    /// Stop soon (see [`AnalyzeArgs::cancel`]).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The opening, with the tracks still to analyse in it.
    opening: Option<Opening>,
    /// Jobs queued or running when the run began: what is done is counted from them.
    queued_at_start: usize,
}

/// How analysis runs at one moment of a run (ADR 0037).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    /// Workers to keep running.
    workers: usize,
    /// Model threads for a worker started now.
    threads: usize,
    /// Background priority (else utility).
    background: bool,
}

/// The shape of a run: during the opening (`opening_left` tracks of it still to analyse) at
/// most `opening_workers`, each with its share of every core (`cores`), at utility priority
/// whether or not a set plays, so that the first tracks finish first; after it, one worker at
/// background priority while a set plays, else the memory-sized pool (`count`), each with its
/// share of the performance cores.
fn shape(
    opening_left: usize,
    opening_workers: usize,
    playing: bool,
    count: usize,
    cores: usize,
    performance_cores: usize,
) -> Shape {
    let threads = model_threads(performance_cores, count);
    if opening_left > 0 {
        let workers = opening_workers.min(count).min(opening_left).max(1);
        Shape {
            workers,
            threads: model_threads(cores, workers),
            background: false,
        }
    } else if playing {
        Shape {
            workers: 1,
            threads,
            background: true,
        }
    } else {
        Shape {
            workers: count,
            threads,
            background: false,
        }
    }
}

/// Threads for each worker's model runtime: the performance cores shared among the workers,
/// at least one. The runtime (rten) otherwise starts a pool as wide as the performance cores
/// in every worker, and several workers then spend their time yielding to each other.
fn model_threads(performance_cores: usize, workers: usize) -> usize {
    (performance_cores / workers.max(1)).max(1)
}

/// The variable the model runtime reads its thread count from (rten 0.24,
/// `threading.rs`: `RTEN_NUM_THREADS`, else the performance cores). It does not read
/// `RAYON_NUM_THREADS`, which earlier builds set to no effect.
const MODEL_THREADS_VAR: &str = "RTEN_NUM_THREADS";

/// Runs `workers.count` child processes until the queue is empty, replacing crashed ones.
#[allow(clippy::print_stdout)]
fn supervise(
    common: &Common,
    db: &Path,
    workers: Workers,
    lib: &mut Library,
    max_attempts: u32,
    key: &CacheKeyParts,
) -> anyhow::Result<()> {
    let exe = std::env::current_exe().context("locating the dj executable")?;
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let performance_cores = crate::ffi::performance_cores();
    // Worker ids start again at 1 in every run: no one is retired from an earlier one.
    lib.retire_workers(&[])?;
    let jobs = workers.jobs.clone();
    // A set playing: one worker at background priority (ADR 0037). It can start while this
    // runs (PF-03: the set starts on the first tracks).
    let playing = || {
        jobs.as_ref()
            .map_or(workers.background, crate::jobs::Scheduler::is_playing)
    };
    // In the live process, analysis is one heavy job among others: it starts when the
    // scheduler admits it, and its workers are stopped while it is not admitted.
    let ticket = workers
        .jobs
        .as_ref()
        .map(|j| j.register(crate::jobs::JobKind::Analysis));
    let cancel = std::sync::Arc::clone(&workers.cancel);
    let cancelled = || cancel.load(std::sync::atomic::Ordering::Acquire);
    if let Some(t) = &ticket
        && !t.checkpoint_unless(&cancel)
    {
        return Ok(());
    }
    let mut paused = false;
    let count = workers.count;
    let opening = workers.opening.unwrap_or(Opening {
        tracks: 0,
        workers: count,
    });
    // The shape now, from the jobs left and whether a set plays.
    let shape_now = |lib: &Library, playing: bool| -> anyhow::Result<Shape> {
        let counts = lib.job_counts()?;
        let done = workers
            .queued_at_start
            .saturating_sub(counts.queued + counts.running);
        Ok(shape(
            opening.tracks.saturating_sub(done),
            opening.workers,
            playing,
            count,
            cores,
            performance_cores,
        ))
    };
    let spawn = |id: u32, shape: Shape| -> anyhow::Result<Worker> {
        let mut cmd = worker_command(&exe, common, db, shape.background);
        cmd.env(MODEL_THREADS_VAR, shape.threads.to_string());
        // Apple's allocator keeps freed memory for reuse by default: a worker's resident size
        // then grows to the sum of every stage's peak, about 900 MB for a 15-minute track. In
        // its space-efficient mode it gives freed pages back, and the worker's peak is the
        // largest stage's (under 700 MB), at the same speed (measured in PF-02, ADR 0037).
        // Read by libmalloc when the process starts; ignored where it is not known.
        cmd.env("MallocSpaceEfficient", "1");
        cmd.arg("--worker-id").arg(id.to_string());
        Worker::start(&mut cmd, id)
    };
    let mut next_id = 1u32;
    let mut children = Pool::default();
    let first = shape_now(lib, playing())?;
    let mut was_background = first.background;
    for _ in 0..first.workers {
        children.0.push(spawn(next_id, first)?);
        next_id += 1;
    }
    let mut restarts = 0;
    let started = Instant::now();
    let mut last_report = Instant::now();
    loop {
        if cancelled() || ending() {
            // Each worker puts its track back as it leaves; any it could not are put back here.
            children.end_all();
            lib.release_running()?;
            return Ok(());
        }
        let mut exited = Vec::new();
        let mut crashed = 0;
        for (i, w) in children.0.iter_mut().enumerate() {
            if let Some(status) = w.exited()? {
                if !status.success() {
                    tracing::warn!("analysis worker {} exited with {status}", w.id);
                    crashed += 1;
                }
                exited.push(i);
            }
        }
        let died_unexpectedly = !exited.is_empty();
        for i in exited.into_iter().rev() {
            children.0.remove(i);
        }
        let live: Vec<u32> = children.0.iter().map(|w| w.id).collect();
        if died_unexpectedly {
            lib.recover_orphans(&live, max_attempts, key)?;
        }
        // A worker that left with success between tracks (to give back memory) is replaced
        // without counting against the restarts; one that crashed counts.
        restarts += crashed;
        let admitted = ticket.as_ref().is_none_or(crate::jobs::Ticket::may_run);
        if admitted == paused {
            for w in &children.0 {
                crate::ffi::pause_process(w.pid(), !admitted);
            }
            paused = !admitted;
        }
        let now = shape_now(lib, playing())?;
        if now.background && !was_background {
            // A set plays and the opening is over: every worker drops to background priority
            // at once, and all but one leave after the track they are on (their tracks are not
            // lost).
            for w in &children.0 {
                crate::ffi::background_process(w.pid());
            }
            let retire: Vec<u32> = children.0.iter().skip(1).map(|w| w.id).collect();
            lib.retire_workers(&retire)?;
        }
        was_background = now.background;
        let counts = lib.job_counts()?;
        while admitted
            && counts.queued > 0
            && children.0.len() < now.workers
            && restarts < MAX_RESTARTS
        {
            children.0.push(spawn(next_id, now)?);
            next_id += 1;
        }
        // Not admitted, with tracks left: wait for the scheduler rather than give up.
        if children.0.is_empty() && (admitted || counts.queued == 0) {
            break;
        }
        if last_report.elapsed() >= Duration::from_secs(5) {
            println!(
                "  {:>5.0} s: {} queued, {} running",
                started.elapsed().as_secs_f64(),
                counts.queued,
                counts.running
            );
            last_report = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// The track a worker is on, shared with its watch ([`watch_for_the_end`]).
type OnJob = std::sync::Arc<std::sync::Mutex<Option<dj_core::ids::TrackId>>>;

fn lock(on: &OnJob) -> std::sync::MutexGuard<'_, Option<dj_core::ids::TrackId>> {
    on.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Ends this worker, on threads of its own, as soon as it has no reason to go on (ADR 0055):
/// SIGTERM or SIGHUP arrived; the pipe on its standard input from `parent` closed (that
/// process is gone, even killed, or dropped the worker); or its parent is no longer `parent`
/// (the process that started it, when not given). It puts the track it was on back in the
/// queue without counting an attempt (through `lib`, a connection of its own), then ends at
/// once: it never waits for the track to finish.
fn watch_for_the_end(
    parent: Option<u32>,
    worker: u32,
    mut lib: Library,
    on_job: OnJob,
) -> anyhow::Result<()> {
    use std::sync::atomic::{AtomicBool, Ordering};
    if !crate::ffi::catch_end_signals() {
        tracing::debug!("could not catch SIGTERM and SIGHUP");
    }
    let pipe_closed = std::sync::Arc::new(AtomicBool::new(false));
    if parent.is_some() {
        let closed = std::sync::Arc::clone(&pipe_closed);
        std::thread::Builder::new()
            .name("dj-parent-pipe".into())
            .spawn(move || {
                let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
                closed.store(true, Ordering::Release);
            })?;
    }
    let parent = parent.unwrap_or_else(std::os::unix::process::parent_id);
    std::thread::Builder::new()
        .name("dj-worker-watch".into())
        .spawn(move || {
            while !crate::ffi::end_asked()
                && !pipe_closed.load(Ordering::Acquire)
                && std::os::unix::process::parent_id() == parent
            {
                std::thread::sleep(WATCH_EVERY);
            }
            // Held until the end: the worker cannot claim another track meanwhile.
            let on = lock(&on_job);
            if let Some(track) = *on {
                let _ = lib.release_job(track, worker);
            }
            crate::ffi::exit_now(0);
        })?;
    Ok(())
}

/// The worker: claims jobs until none are left.
pub(crate) fn run_worker(args: WorkerArgs) -> anyhow::Result<ExitCode> {
    // Background while a set plays: throttled, it can never compete with audio. Otherwise
    // utility: background is about four times slower, which made a cold start take minutes.
    if args.background {
        if !crate::ffi::enter_background_priority() {
            tracing::debug!("could not enter background priority");
        }
    } else if !crate::ffi::enter_utility_priority() {
        tracing::debug!("could not enter utility priority");
    }
    let config = load_config(args.common.config.as_deref())?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let on_job = OnJob::default();
    watch_for_the_end(
        args.parent,
        args.worker_id,
        Library::open(&db)?,
        std::sync::Arc::clone(&on_job),
    )?;
    let models = crate::paths::models_dir(args.common.models.clone());
    let decoder = file_decoder().clone();
    let mut analyzer = Analyzer::new(config.analysis.clone(), Some(&models));
    let key = cache_key(&analyzer, &decoder)?;
    let mut lib = Library::open(&db)?;
    if let Some(dir) = &args.system_activity_for {
        for (track, path) in lacking_system_activity(&lib, dir, &key.key())? {
            system_activity(&mut lib, &config, track, &path)?;
        }
        return Ok(ExitCode::SUCCESS);
    }
    loop {
        // Claimed under the lock the watch takes before it ends the process, so it always
        // knows the track this worker is on.
        let job = {
            let mut on = lock(&on_job);
            let job = lib.claim_job(args.worker_id)?;
            *on = job.as_ref().map(|j| j.track_id);
            job
        };
        let Some(job) = job else {
            break;
        };
        if job.cache_key != key.key() {
            // Queued under a different setup (another run changed config or models).
            lib.fail_job(&job, "analysis setup changed while queued", 1, &key)?;
            continue;
        }
        // The beat model's earlier output on this audio, if any: an analysis change elsewhere
        // need not run the model again.
        let file_decoder = decoder.decoder_id_for(&job.path).to_owned();
        let model = model_key(&key.beat_tracker, &config, &file_decoder);
        if let Some(raw) = lib
            .model_output(job.track_id, &model)?
            .and_then(|json| serde_json::from_str(&json).ok())
        {
            analyzer.use_cached_beats(key.beat_tracker.clone(), raw);
        }
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            analyzer.analyze_file(&decoder, &job.path, job.track_id)
        }));
        match result {
            Ok(Ok((analysis, diagnostics))) => {
                if let Some((tracker, raw)) = diagnostics.model_beats
                    && let Ok(json) = serde_json::to_string(&raw)
                {
                    lib.store_model_output(
                        job.track_id,
                        &model_key(&tracker, &config, &file_decoder),
                        &json,
                    )?;
                }
                lib.complete_job(&job, &AnalysisOutcome::Complete(Box::new(analysis)))?;
                system_activity(&mut lib, &config, job.track_id, &job.path)?;
            }
            Ok(Err(e)) => {
                tracing::warn!("{}: {e}", job.path.display());
                // A protected file never decodes: it fails for good at once, saying why.
                let attempts = if matches!(
                    e,
                    dj_analysis::AnalysisError::Decode(dj_core::decode::DecodeError::Protected)
                ) {
                    1
                } else {
                    config.library.max_attempts
                };
                lib.fail_job(&job, &e.to_string(), attempts, &key)?;
            }
            Err(_) => {
                tracing::error!("{}: analysis panicked", job.path.display());
                lib.fail_job(&job, "analysis panicked", config.library.max_attempts, &key)?;
            }
        }
        // A worker still holding more than half its budget between tracks (memory the
        // allocator kept) leaves, and the supervisor starts a fresh one for the next track, so
        // one track's peak never carries into the next's (ADR 0037).
        if crate::ffi::process_usage(std::process::id())
            .is_some_and(|u| u.footprint_bytes > RECYCLE_ABOVE_BYTES)
        {
            return Ok(ExitCode::SUCCESS);
        }
        // Asked to leave: a set started, and one worker is enough beside it (PF-03).
        if lib.is_retired(args.worker_id)? {
            return Ok(ExitCode::SUCCESS);
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Asks Apple's Music Understanding framework for a track's instrument activity and stores it
/// (ST-06), once per track: a library keeps the answer it first got, whatever the OS does
/// later. Where the framework is absent, or the setting is off, nothing happens; a file the
/// framework refuses is logged and keeps our own split.
fn system_activity(
    lib: &mut Library,
    config: &Config,
    track: dj_core::ids::TrackId,
    path: &Path,
) -> anyhow::Result<()> {
    use dj_core::stems::SYSTEM_ACTIVITY_SOURCE;
    if !config.analysis.stems.system_activity
        || !crate::ffi::music_understanding::available()
        || lib.has_system_activity(track, SYSTEM_ACTIVITY_SOURCE)?
    {
        return Ok(());
    }
    match crate::ffi::music_understanding::instrument_activity(path) {
        Ok(frames) => lib.store_system_activity(track, &frames)?,
        Err(e) => tracing::info!("{}: Apple's music analysis {e}", path.display()),
    }
    Ok(())
}

/// The tracks of `dir` analysed under `key`, with no job pending, that have no answer from
/// Apple's analysis stored yet (path order).
fn lacking_system_activity(
    lib: &Library,
    dir: &Path,
    key: &str,
) -> anyhow::Result<Vec<(dj_core::ids::TrackId, PathBuf)>> {
    let mut out = Vec::new();
    for t in lib.folder_tracks(dir)? {
        if t.job.is_none()
            && t.cache_key.as_deref() == Some(key)
            && !lib.has_system_activity(t.track_id, dj_core::stems::SYSTEM_ACTIVITY_SOURCE)?
        {
            out.push((t.track_id, t.path));
        }
    }
    Ok(out)
}

/// After the jobs: tracks analysed earlier (cache hits) that have no answer from Apple's
/// analysis get one, from one worker process (a fault in the framework cannot reach the
/// caller, which may be playing a set). Nothing happens where the framework is absent or the
/// setting is off.
fn backfill_system_activity(
    args: &AnalyzeArgs,
    db: &Path,
    lib: &mut Library,
    key: &CacheKeyParts,
) -> anyhow::Result<()> {
    let config = load_config(args.common.config.as_deref())?;
    if !config.analysis.stems.system_activity
        || !crate::ffi::music_understanding::available()
        || lacking_system_activity(lib, &args.dir, &key.key())?.is_empty()
    {
        return Ok(());
    }
    let background = args
        .jobs
        .as_ref()
        .map_or(args.background, crate::jobs::Scheduler::is_playing);
    let exe = std::env::current_exe().context("locating the dj executable")?;
    let mut cmd = worker_command(&exe, &args.common, db, background);
    cmd.arg("--worker-id")
        .arg("0")
        .arg("--system-activity-for")
        .arg(&args.dir);
    let mut pool = Pool(vec![
        Worker::start(&mut cmd, 0).context("starting Apple's music analysis")?,
    ]);
    loop {
        if let Some(w) = pool.0.first_mut()
            && let Some(status) = w.exited()?
        {
            if !status.success() {
                tracing::warn!("Apple's music analysis exited with {status}");
            }
            return Ok(());
        }
        if ending()
            || args
                .cancel
                .as_ref()
                .is_some_and(|c| c.load(std::sync::atomic::Ordering::Acquire))
        {
            pool.end_all();
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 18 cores, 6 of them the fastest tier, nine workers by memory: the development Mac.
    fn on_dev_mac(opening_left: usize, playing: bool) -> Shape {
        shape(opening_left, 2, playing, 9, 18, 6)
    }

    #[test]
    fn the_opening_runs_two_wide_workers_at_utility_priority_playing_or_not() {
        for playing in [false, true] {
            assert_eq!(
                on_dev_mac(8, playing),
                Shape {
                    workers: 2,
                    threads: 9,
                    background: false
                }
            );
        }
        // Its last track: one worker is enough to start.
        assert_eq!(on_dev_mac(1, true).workers, 1);
    }

    #[test]
    fn after_the_opening_one_background_worker_plays_beside_a_set_else_the_pool() {
        assert_eq!(
            on_dev_mac(0, true),
            Shape {
                workers: 1,
                threads: 1,
                background: true
            }
        );
        assert_eq!(
            on_dev_mac(0, false),
            Shape {
                workers: 9,
                threads: 1,
                background: false
            }
        );
    }

    #[test]
    fn the_opening_never_runs_more_workers_than_memory_allows() {
        // A machine with room for one worker: one, with every core.
        assert_eq!(
            shape(8, 2, false, 1, 8, 4),
            Shape {
                workers: 1,
                threads: 8,
                background: false
            }
        );
    }

    #[test]
    fn the_opening_follows_the_configuration_and_stays_inside_the_memory_while_playing() {
        let mut config = dj_core::config::LibraryConfig::default();
        assert_eq!(
            Opening::of(&config),
            Opening {
                tracks: 8,
                workers: 2
            }
        );
        // More tracks to start on than two: still two workers (1.4 GB beside a set); the
        // opening lasts at least as long as the wait.
        config.start_after_tracks = 12;
        assert_eq!(
            Opening::of(&config),
            Opening {
                tracks: 12,
                workers: OPENING_WORKERS_MAX
            }
        );
        assert!(
            OPENING_WORKERS_MAX as u64 * dj_core::config::WORKER_MEMORY_BYTES
                <= 1_536 * 1024 * 1024
        );
    }
}

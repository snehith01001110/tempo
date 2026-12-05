//! `dj play` and `dj serve`: a live set on the output device, steered from the console and/or
//! the HTTP API, with the session saved every second and resumable after a restart.
//!
//! `dj serve` may start without music: a client chooses a folder through the API, which is
//! analysed in the background and then played, replacing any set already playing (ADR 0021).

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_core::config::Config;
use dj_core::ids::{Digest, TrackId};
use dj_engine::{
    AudioOutput, Controller, CpalOutput, FrameSource, LiveStatus, MockOutput, live, prepare,
};
use dj_planner::{PlanTrack, Planner};
use dj_server::auth::ApiToken;
use dj_server::{
    Ack, ApiCommand, ApiKind, ApiOptions, Command, CommandKind, ControlLink, FeedbackCommand,
    FolderAck, LibraryState, LibraryStatus, LibraryTrack, MetricsView, MusicAction,
    PendingSkipView, PlayingView, Rateable, Ratings, RecordContext, RequestView, Session, Snapshot,
    StatusView, TrackView, TransitionView, UiFiles, status_sample,
};

use crate::analyze::{Common, load_config};
use crate::library::{MediaCache, Tracks, tracks};

/// `dj play`.
#[derive(Debug, Args)]
pub(crate) struct PlayArgs {
    /// Folder of audio files. `dj serve` may leave it out and have a client choose one; it then
    /// plays the folder it played last, if any.
    pub(crate) dir: Option<PathBuf>,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Track to open with (file name or its start).
    #[arg(long)]
    pub(crate) first: Option<String>,
    /// Play into a silent virtual device running in real time (no sound card needed).
    #[arg(long)]
    pub(crate) mock: bool,
    /// Stop after this many seconds (default: run until `quit` or Ctrl-C).
    #[arg(long)]
    pub(crate) seconds: Option<f64>,
    /// Analysis worker processes (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Resume the saved session (track, position, history, requests) instead of starting anew.
    #[arg(long)]
    pub(crate) resume: bool,
    /// Where the session snapshot and command log are kept (default: $DJ_HOME).
    #[arg(long)]
    pub(crate) state_dir: Option<PathBuf>,
}

/// `dj serve`.
#[derive(Debug, Args)]
pub(crate) struct ServeArgs {
    #[command(flatten)]
    pub(crate) play: PlayArgs,
    /// Address for the HTTP and WebSocket API.
    #[arg(long, default_value = "127.0.0.1:7878")]
    pub(crate) listen: SocketAddr,
    /// Also read commands from stdin.
    #[arg(long)]
    pub(crate) console: bool,
    /// Serve a built UI from this directory (`ui/dist`) at the API's address.
    #[arg(long)]
    pub(crate) ui: Option<PathBuf>,
    /// Another name clients may reach the API by (`Host`), besides its address, `localhost`
    /// and `127.0.0.1`. Repeatable.
    #[arg(long = "allow-host", value_name = "NAME[:PORT]")]
    pub(crate) allow_hosts: Vec<String>,
    /// Another origin whose pages may call the API, such as the UI dev server
    /// `http://localhost:5173`. Repeatable.
    #[arg(long = "allow-origin", value_name = "ORIGIN")]
    pub(crate) allow_origins: Vec<String>,
    /// Let any program on this Mac use the API without its token, as before M10. For
    /// development and tests only; never in the app.
    #[arg(long)]
    pub(crate) no_token: bool,
    /// Quit when standard input closes, ending the analysis workers too. The app starts the
    /// engine with a pipe on its standard input, so the engine never outlives the app, even
    /// when the app is killed (RL-06, ADR 0040).
    #[arg(long, conflicts_with = "console")]
    pub(crate) quit_when_stdin_closes: bool,
}

/// The API's token: none with `--no-token`; `DJ_API_TOKEN` when a script that starts the
/// engine chose it; otherwise a new random one. The second value says whether to print it.
fn api_token(no_token: bool) -> anyhow::Result<(Option<ApiToken>, bool)> {
    if no_token {
        return Ok((None, false));
    }
    match std::env::var("DJ_API_TOKEN") {
        Ok(text) => Ok((
            Some(ApiToken::from_text(&text).context("DJ_API_TOKEN")?),
            false,
        )),
        Err(_) => Ok((
            Some(ApiToken::generate().context("making the API token")?),
            true,
        )),
    }
}

/// How often the control loop runs.
const TICK: Duration = Duration::from_millis(20);
const SNAPSHOT_FILE: &str = "session.json";
const COMMAND_LOG_FILE: &str = "commands.jsonl";
/// The folder `dj serve` played last, so the next start plays it again.
const FOLDER_FILE: &str = "folder.txt";

pub(crate) fn run(args: PlayArgs) -> anyhow::Result<ExitCode> {
    let dir = args
        .dir
        .clone()
        .context("dj play needs a folder of music")?;
    let config = load_config(args.common.config.as_deref())?;
    let state_dir = state_dir(&args)?;
    // With the licence check built in (off by default, RL-08).
    crate::licence::may_start_set(&state_dir).map_err(|why| anyhow::anyhow!(why))?;
    let library = tracks(&dir, &args.common, args.workers, &config, false, None)?;
    let db = args
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let mut set = LiveSet::start(
        &config,
        library,
        args.mock,
        args.first.as_deref(),
        &state_dir,
        args.resume,
        &db,
        None,
    )?;
    // Stems are separated behind the set (ST-04), under a scheduler of its own.
    let jobs = crate::jobs::Scheduler::new(1);
    jobs.set_playing(true);
    let separation = set.start_stems(&args.common, &db, jobs);
    let lines = console_lines();
    let started = Instant::now();
    let mut seq = 0u64;
    'run: loop {
        while let Ok(line) = lines.try_recv() {
            if !set.console_line(&line, &mut seq) {
                break 'run;
            }
        }
        set.tick()?;
        set.stems(&separation);
        if args
            .seconds
            .is_some_and(|s| started.elapsed().as_secs_f64() >= s)
        {
            break;
        }
        std::thread::sleep(TICK);
    }
    set.stop()?;
    Ok(ExitCode::SUCCESS)
}

#[allow(clippy::print_stdout)] // the operator's console
pub(crate) fn serve(args: ServeArgs) -> anyhow::Result<ExitCode> {
    // Before anything slow: a wrong UI directory fails at once.
    let ui = match &args.ui {
        Some(dir) => {
            let files = UiFiles::load(dir)
                .with_context(|| format!("loading the UI from {}", dir.display()))?;
            Some(files)
        }
        None => None,
    };
    let play = &args.play;
    let config = load_config(play.common.config.as_deref())?;
    let state_dir = state_dir(play)?;
    let (token, print_token) = api_token(args.no_token)?;
    // The API answers from the start, before any music is analysed.
    let options = ApiOptions {
        token: token.clone(),
        session_id: session_id(),
        library: Vec::new(),
        ui,
        allow_hosts: args.allow_hosts.clone(),
        allow_origins: args.allow_origins.clone(),
        // Number-and-letter key codes wait for counsel in the sellable build (ADR 0041).
        letter_key_codes: dj_analysis::models::RESEARCH_MODELS_BUILT,
        // The personal build says so in Health (ADR 0024).
        personal_build: dj_analysis::models::RESEARCH_MODELS_BUILT,
        // The licence as the console shows it, and adding a licence file (RL-08): none
        // without the licence check.
        licensing: crate::licence::licensing(&state_dir),
    };
    let with_ui = options.ui.is_some();
    let (server, mut link) = dj_server::serve(args.listen, options)
        .with_context(|| format!("listening on {}", args.listen))?;
    println!("API on http://{}/v1/", server.addr());
    // A token the engine made is printed once, for the person who started it; one a script
    // chose (DJ_API_TOKEN) is that script's to use.
    match (&token, print_token) {
        (None, _) => println!("API token: none (--no-token): any program on this Mac may use it"),
        (Some(t), true) => println!("API token: {}", t.as_str()),
        (Some(_), false) => println!("API token: from DJ_API_TOKEN"),
    }
    if with_ui {
        match (&token, print_token) {
            (Some(t), true) => println!("UI on http://{}/?token={}", server.addr(), t.as_str()),
            _ => println!("UI on http://{}/", server.addr()),
        }
    }

    let workers = config.library.workers_for(
        std::thread::available_parallelism().map_or(2, std::num::NonZero::get),
        crate::ffi::physical_memory(),
    );
    let db = play
        .common
        .db
        .clone()
        .unwrap_or_else(crate::paths::default_db);
    let mut sup = Supervisor {
        config,
        args: play,
        state_dir,
        db,
        set: None,
        analysis: None,
        folder: None,
        library: LibraryStatus::default(),
        jobs: crate::jobs::Scheduler::new(workers),
        separation: None,
        workers,
    };
    sup.jobs.watch_pressure();
    // The operator chooses the music at every start; only `--resume` goes back to the folder
    // the saved set came from.
    let remembered = std::fs::read_to_string(sup.state_dir.join(FOLDER_FILE))
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| play.resume && p.is_dir());
    match play.dir.clone().or(remembered) {
        Some(dir) => {
            let ack = sup.load(dir, play.resume, play.first.clone());
            if !ack.accepted {
                anyhow::bail!("{}", ack.message);
            }
        }
        None => println!("no music yet: choose a folder in the console"),
    }

    let lines = if args.console {
        console_lines()
    } else {
        mpsc::channel().1
    };
    let parent = args.quit_when_stdin_closes.then(stdin_closed);
    let mut parent_left = false;
    // `--seconds` counts from when the set starts (as it did when analysis ran before
    // anything else), so a slow analysis does not eat the time. With no folder to load, it
    // counts from now.
    let mut started = sup.folder.is_none().then(Instant::now);
    let mut seq = 0u64;
    'run: loop {
        if let Some(rx) = &parent
            && !matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty))
        {
            println!("standard input closed: quitting");
            parent_left = true;
            break 'run;
        }
        while let Ok(line) = lines.try_recv() {
            match sup.set.as_mut() {
                Some(set) => {
                    if !set.console_line(&line, &mut seq) {
                        break 'run;
                    }
                }
                None if matches!(line.trim(), "quit" | "exit") => break 'run,
                None => println!("no music yet: choose a folder in the console"),
            }
        }
        while let Some(req) = link.try_recv() {
            let ack = match sup.set.as_mut() {
                Some(set) => set.api_command(req.command),
                None => Ack {
                    request_id: req.command.request_id,
                    accepted: false,
                    effective_at_s: None,
                    message: "no music yet: choose a folder first".into(),
                },
            };
            let _ = req.reply.send(ack);
        }
        while let Some(req) = link.try_recv_feedback() {
            let ack = match sup.set.as_mut() {
                Some(set) => set.rate(req.command),
                None => Ack {
                    request_id: req.command.request_id,
                    accepted: false,
                    effective_at_s: None,
                    message: "nothing is playing".into(),
                },
            };
            let _ = req.reply.send(ack);
        }
        while let Some(req) = link.try_recv_music() {
            let ack = match req.action {
                MusicAction::Load(folder) => sup.load(folder, false, None),
                MusicAction::Play { resume } => sup.play(resume),
                MusicAction::Stop => sup.stop()?,
            };
            let _ = req.reply.send(ack);
        }
        sup.poll_analysis(&mut link)?;
        if started.is_none() && (sup.set.is_some() || sup.folder.is_none()) {
            started = Some(Instant::now());
        }
        let mut view = match sup.set.as_mut() {
            Some(set) => {
                let status = set.tick()?;
                if let Some(sep) = &sup.separation {
                    set.stems(sep);
                }
                if std::mem::take(&mut set.assets_dirty) {
                    link.set_assets(set.assets());
                }
                if let Some(map) = set.transition_details() {
                    link.set_transitions(map);
                }
                if std::mem::take(&mut set.pool_dirty) {
                    link.set_library(sup.library.folder.clone(), set.listed.clone());
                    link.set_assets(set.assets());
                    sup.library.pool = Some(set.session.pool_len() as u32);
                }
                if std::mem::take(&mut set.set_log_dirty) {
                    link.set_log(dj_server::SetLogView {
                        session_id: String::new(),
                        transitions: set.set_log.iter().rev().cloned().collect(),
                    });
                }
                set.view(&status)
            }
            None => StatusView::default(),
        };
        view.library = sup.library.clone();
        view.library.work = sup.work();
        view.library.stems = sup.stems_view();
        link.publish(view);
        if let (Some(limit), Some(started)) = (play.seconds, started)
            && started.elapsed().as_secs_f64() >= limit
        {
            break;
        }
        std::thread::sleep(TICK);
    }
    drop(server);
    // The set is saved first: a separation (personal build) finishes its chunk before it
    // stops, which under load takes longer than the app waits before ending the engine.
    if let Some(set) = sup.set.take() {
        set.stop()?;
    }
    if let Some(sep) = sup.separation.take() {
        if parent_left {
            // Asked to stop, not waited for: the process group ends below.
            drop(sep);
        } else {
            sep.stop();
        }
    }
    // The analysis workers (processes of their own) are ended and waited for, the tracks they
    // were on put back in the queue; any still there leave when this process does (ADR 0055).
    crate::analyze::end_workers(Duration::from_secs(3));
    Ok(ExitCode::SUCCESS)
}

/// Signals once standard input reaches its end (or fails): whoever started the engine is gone.
fn stdin_closed() -> mpsc::Receiver<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        // Whoever started the engine is gone: its analysis workers are asked to end now, and
        // no new one starts (found with the personal app, whose beat model keeps workers busy
        // longer). The control loop still saves the set, even if the app's SIGTERM comes first.
        crate::ffi::ignore_sigterm();
        crate::analyze::end_workers(std::time::Duration::ZERO);
        let _ = tx.send(());
    });
    rx
}

fn state_dir(args: &PlayArgs) -> anyhow::Result<PathBuf> {
    let dir = args.state_dir.clone().unwrap_or_else(crate::paths::dj_home);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// Lines typed on stdin, read on their own thread.
#[allow(clippy::print_stdout)] // the operator's console
fn console_lines() -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    println!("commands: next <track> | soon <track> [n] | skip | status | quit");
    rx
}

/// One run of analysis of a folder on its own thread (the work runs in worker processes): the
/// folder just chosen, or the playing one scanned again for files added or removed.
struct Analysis {
    folder: PathBuf,
    thread: JoinHandle<anyhow::Result<ExitCode>>,
    /// Set to stop the run (another folder was chosen).
    cancel: Arc<AtomicBool>,
}

/// The folder chosen last and its pool of tracks, from its choice until another folder or a
/// stop (PF-03).
struct Folder {
    path: PathBuf,
    /// Continue the saved session when the set starts.
    resume: bool,
    /// Its set has started.
    started: bool,
    /// The track to open with (`--first`, for the folder given at start only).
    first: Option<String>,
    /// Hands over the first tracks, then every track that joins or leaves.
    watch: crate::pool::Watch,
    /// When the folder was last scanned for files added or removed.
    scanned: Instant,
}

/// What `dj serve` runs: at most one set playing, and at most one folder being analysed.
struct Supervisor<'a> {
    config: Config,
    args: &'a PlayArgs,
    state_dir: PathBuf,
    db: PathBuf,
    set: Option<LiveSet>,
    analysis: Option<Analysis>,
    folder: Option<Folder>,
    library: LibraryStatus,
    /// Every heavy job of this process waits its turn here (PF-07, ADR 0037).
    jobs: crate::jobs::Scheduler,
    /// Separates the folder's stems behind the set (ST-04); kept while the set is stopped,
    /// replaced with the folder.
    separation: Option<crate::stems::Separation>,
    /// Analysis workers with nothing playing.
    workers: usize,
}

impl Supervisor<'_> {
    /// Stops the music, saving the session; the engine and the API keep running.
    #[allow(clippy::print_stdout)]
    fn stop(&mut self) -> anyhow::Result<FolderAck> {
        let folder = self.library.folder.clone();
        let Some(set) = self.set.take() else {
            return Ok(FolderAck::refused(folder, "nothing is playing"));
        };
        set.stop()?;
        self.jobs.set_playing(false);
        // The pool stops with the set; analysis of the folder goes on, and the next play
        // starts from what it has done.
        self.folder = None;
        println!("stopped by a client; the set is saved");
        self.library.state = LibraryState::Stopped;
        self.library.pool = None;
        Ok(FolderAck {
            accepted: true,
            folder,
            cancelled: false,
            message: "stopped; resume continues where it stopped".into(),
        })
    }

    /// Plays the current folder again: resumed where it stopped, or a new set.
    fn play(&mut self, resume: bool) -> FolderAck {
        if self.set.is_some() {
            return FolderAck::refused(self.library.folder.clone(), "already playing");
        }
        match self.library.folder.clone() {
            Some(folder) => self.load(PathBuf::from(folder), resume, None),
            None => FolderAck::refused(None, "no music yet: choose a folder first"),
        }
    }

    /// Starts analysing `folder`; its set starts (or replaces the current one) when its first
    /// tracks are analysed (PF-03), resumed from the saved session when `resume` is set,
    /// opening with the track `first` names if given. The rest of the folder joins the set as
    /// it is analysed.
    #[allow(clippy::print_stdout)]
    fn load(&mut self, folder: PathBuf, resume: bool, first: Option<String>) -> FolderAck {
        let shown = Some(folder.display().to_string());
        if !folder.is_dir() {
            return FolderAck::refused(shown, "no such folder on the engine's machine");
        }
        // With the licence check built in (off by default, RL-08): no new set after the trial
        // without a licence; the set playing goes on.
        if let Err(why) = crate::licence::may_start_set(&self.state_dir) {
            return FolderAck::refused(shown, why);
        }
        let folder = folder.canonicalize().unwrap_or(folder);
        // One analysis at a time: the run of the folder chosen before stops, and the tracks it
        // was on are queued again.
        self.cancel_analysis();
        println!("analysing {}", folder.display());
        if let Some(set) = self.set.as_mut() {
            set.signal(dj_server::SignalKind::FolderChanged);
        }
        let playing = self.set.is_some();
        let must_have = if resume {
            std::fs::read_to_string(self.state_dir.join(SNAPSHOT_FILE))
                .ok()
                .and_then(|t| serde_json::from_str::<Snapshot>(&t).ok())
                .map(|s| s.current)
        } else {
            None
        };
        let watch = crate::pool::watch(crate::pool::WatchArgs {
            folder: folder.clone(),
            db: self.db.clone(),
            config: self.config.clone(),
            // The first tracks are analysed by the opening's workers (ADR 0037).
            workers: crate::analyze::Opening::of(&self.config.library)
                .workers
                .min(self.workers),
            must_have,
            first: first.clone(),
            models: crate::paths::models_dir(self.args.common.models.clone()),
        });
        let watch = match watch {
            Ok(w) => w,
            Err(e) => return FolderAck::refused(shown, format!("could not start: {e}")),
        };
        if let Err(e) = self.spawn_analysis(&folder, &watch) {
            return FolderAck::refused(shown, format!("could not start analysis: {e}"));
        }
        self.folder = Some(Folder {
            path: folder.clone(),
            resume,
            started: false,
            first,
            watch,
            scanned: Instant::now(),
        });
        self.library = LibraryStatus {
            folder: Some(folder.display().to_string()),
            state: LibraryState::Analysing,
            pending: None,
            starts_after: None,
            starts_in_s: None,
            // Still describes the playing set until the new one replaces it.
            pool: self.library.pool,
            message: None,
            without_beat_model: self.library.without_beat_model,
            work: Vec::new(),
            stems: None,
        };
        FolderAck {
            accepted: true,
            folder: Some(folder.display().to_string()),
            cancelled: false,
            message: if playing {
                "analysing; the current set plays until the new one starts".into()
            } else {
                "analysing; the set starts when the first songs are ready".into()
            },
        }
    }

    /// Starts a run of analysis of `folder` on its own thread, which tells `watch` what it
    /// queued. The folder's first tracks are analysed by the opening's wide workers; after them,
    /// while a set plays, one worker runs at background priority (ADR 0037).
    fn spawn_analysis(&mut self, folder: &Path, watch: &crate::pool::Watch) -> anyhow::Result<()> {
        let cancel = Arc::new(AtomicBool::new(false));
        let args = crate::analyze::AnalyzeArgs {
            dir: folder.to_owned(),
            common: self.args.common.clone(),
            workers: self.args.workers,
            report: None,
            background: self.set.is_some(),
            jobs: Some(self.jobs.clone()),
            queued: Some(watch.queued.clone()),
            cancel: Some(Arc::clone(&cancel)),
            opening: Some(crate::analyze::Opening::of(&self.config.library)),
        };
        watch.analysing.store(true, Ordering::Release);
        let thread = std::thread::Builder::new()
            .name("dj-analysis".into())
            .spawn(move || crate::analyze::run(args))?;
        self.analysis = Some(Analysis {
            folder: folder.to_owned(),
            thread,
            cancel,
        });
        Ok(())
    }

    /// Stops the analysis running, if any, and waits for it (its workers are stopped at once).
    fn cancel_analysis(&mut self) {
        if let Some(a) = self.analysis.take() {
            a.cancel.store(true, Ordering::Release);
            if let Ok(Err(e)) = a.thread.join() {
                tracing::warn!("analysis of {} stopped: {e:#}", a.folder.display());
            }
        }
    }

    /// Follows analysis and the pool: starts the set when its first tracks are ready, hands
    /// the set every track that joins or leaves, scans the playing folder again now and then.
    #[allow(clippy::print_stdout)]
    fn poll_analysis(&mut self, link: &mut ControlLink) -> anyhow::Result<()> {
        if self
            .analysis
            .as_ref()
            .is_some_and(|a| a.thread.is_finished())
            && let Some(a) = self.analysis.take()
        {
            let result = a
                .thread
                .join()
                .map_err(|_| anyhow::anyhow!("analysis crashed"))
                .and_then(|r| r);
            let ours = self.folder.as_ref().filter(|f| f.path == a.folder);
            if let Some(f) = ours {
                f.watch.analysing.store(false, Ordering::Release);
            }
            if let Err(e) = result {
                let started = ours.is_some_and(|f| f.started);
                if ours.is_some() && !started {
                    self.fail(a.folder.display().to_string(), format!("{e:#}"));
                } else {
                    tracing::warn!("analysing {}: {e:#}", a.folder.display());
                }
            }
        }
        let events: Vec<crate::pool::PoolEvent> = match &self.folder {
            Some(f) => f.watch.events.try_iter().collect(),
            None => Vec::new(),
        };
        for event in events {
            match event {
                crate::pool::PoolEvent::Progress(p) => {
                    self.library.pending = (p.pending > 0).then_some(p.pending);
                    self.library.starts_after = p.needed;
                    self.library.starts_in_s = p.eta_s;
                }
                crate::pool::PoolEvent::Start(tracks) => self.start(tracks, link)?,
                crate::pool::PoolEvent::Changed { added, removed } => {
                    if let Some(set) = self.set.as_mut()
                        && self.folder.as_ref().is_some_and(|f| f.started)
                    {
                        // Stems and activity as at the start (ST-04, AN-03).
                        let mut added = added;
                        let models = crate::paths::models_dir(self.args.common.models.clone());
                        let ready = added.mark_stems(&self.config, &models, &self.db, false);
                        let joined = set.pool_changed(added, removed);
                        // Tracks that joined are separated behind the set too (ST-04); those
                        // with stems stored are announced to the session (a logged input).
                        if let Some(sep) = &self.separation
                            && !joined.is_empty()
                        {
                            sep.add_tracks(set.stem_tracks(Some(&joined)), &ready);
                        }
                    }
                }
                crate::pool::PoolEvent::Failed(why) => {
                    let started = self.folder.as_ref().is_some_and(|f| f.started);
                    let folder = self.library.folder.clone().unwrap_or_default();
                    if started {
                        tracing::warn!("following {folder}: {why}");
                    } else {
                        self.cancel_analysis();
                        self.fail(folder, why);
                    }
                }
            }
        }
        // While the set plays, its folder is scanned again now and then: a track dropped in
        // joins the set when it is analysed, a track taken out leaves it (PF-03).
        let every = Duration::from_secs_f64(self.config.library.rescan_interval_s);
        if self.set.is_some()
            && self.analysis.is_none()
            && let Some(f) = self.folder.take()
        {
            let mut f = f;
            if f.started && f.scanned.elapsed() >= every {
                f.scanned = Instant::now();
                let path = f.path.clone();
                if let Err(e) = self.spawn_analysis(&path, &f.watch) {
                    tracing::warn!("scanning {} again: {e:#}", path.display());
                }
            }
            self.folder = Some(f);
        }
        Ok(())
    }

    /// The folder cannot be played: says why. A set already playing keeps playing.
    #[allow(clippy::print_stdout)]
    fn fail(&mut self, folder: String, why: String) {
        println!("could not use {folder}: {why}");
        self.folder = None;
        self.library = LibraryStatus {
            folder: Some(folder),
            state: LibraryState::Failed,
            pending: None,
            starts_after: None,
            starts_in_s: None,
            pool: self.library.pool,
            message: Some(why),
            without_beat_model: self.library.without_beat_model,
            work: Vec::new(),
            stems: None,
        };
    }

    /// The first tracks are analysed: the new set replaces the old one (a short gap, then the
    /// new set from its start).
    #[allow(clippy::print_stdout)]
    fn start(&mut self, tracks: Tracks, link: &mut ControlLink) -> anyhow::Result<()> {
        let Some((path, resume, first)) = self
            .folder
            .as_ref()
            .map(|f| (f.path.clone(), f.resume, f.first.clone()))
        else {
            return Ok(());
        };
        let folder = path.display().to_string();
        // Tracks whose stems are stored and measured have them from the start (ST-04).
        // Checked again before the set playing stops (RL-08): refused, it plays on.
        if let Err(why) = crate::licence::may_start_set(&self.state_dir) {
            self.cancel_analysis();
            self.fail(folder, why);
            return Ok(());
        }
        let mut tracks = tracks;
        let models = crate::paths::models_dir(self.args.common.models.clone());
        tracks.mark_stems(&self.config, &models, &self.db, false);
        if let Some(old) = self.set.take() {
            old.stop()?;
            self.jobs.set_playing(false);
        }
        let set = match LiveSet::start(
            &self.config,
            tracks,
            self.args.mock,
            first.as_deref(),
            &self.state_dir,
            resume,
            &self.db,
            Some(self.jobs.clone()),
        ) {
            Ok(set) => set,
            Err(e) => {
                self.cancel_analysis();
                self.fail(folder, format!("{e:#}"));
                return Ok(());
            }
        };
        if let Some(old) = self.separation.take() {
            old.stop();
        }
        let mut set = set;
        self.separation = Some(set.start_stems(&self.args.common, &self.db, self.jobs.clone()));
        link.set_session_id(set.session_id.clone());
        link.set_assets(set.assets());
        link.set_library(Some(folder.clone()), set.listed.clone());
        if let Err(e) = std::fs::write(self.state_dir.join(FOLDER_FILE), &folder) {
            tracing::warn!("remembering the folder: {e}");
        }
        let without_beat_model = set.without_beat_model();
        if without_beat_model > 0 {
            println!(
                "{without_beat_model} tracks were analysed without the beat model; fetch it \
                 (scripts/fetch-models) and they are analysed again at the next start"
            );
        }
        println!(
            "the set starts with {} tracks; the rest join it as they are analysed",
            set.library.plan.len()
        );
        self.library = LibraryStatus {
            folder: Some(folder),
            state: LibraryState::Ready,
            pending: self.library.pending,
            starts_after: None,
            starts_in_s: None,
            pool: Some(set.session.pool_len() as u32),
            message: None,
            without_beat_model,
            work: Vec::new(),
            stems: None,
        };
        if let Some(f) = self.folder.as_mut() {
            f.started = true;
        }
        self.set = Some(set);
        self.jobs.set_playing(true);
        Ok(())
    }

    /// Where the folder's stems stand, for the status.
    fn stems_view(&self) -> Option<dj_server::StemsView> {
        let sep = self.separation.as_ref()?;
        let st = sep.status();
        Some(dj_server::StemsView {
            note: st.separator.as_ref().err().cloned(),
            separator: st.separator.ok(),
            ready: st.ready,
            total: st.total,
            separating: st
                .separating
                .zip(self.set.as_ref())
                .map(|(id, set)| track_view(id, &set.library)),
            cache_bytes: st.cache_bytes,
            full: st.full,
        })
    }

    /// The heavy jobs, in words, for the status.
    fn work(&self) -> Vec<dj_server::WorkView> {
        use crate::jobs::Standing;
        self.jobs
            .status(Instant::now())
            .into_iter()
            .map(|l| dj_server::WorkView {
                what: l.kind.words().to_owned(),
                state: match l.standing {
                    Standing::Running => "running",
                    Standing::Queued => "queued",
                    Standing::AfterUnderrun => "paused after an underrun",
                    Standing::MemoryShort => "paused: memory is short",
                }
                .to_owned(),
            })
            .collect()
    }
}

/// One live set: a library, its session, the render thread and the output device.
struct LiveSet {
    config: Config,
    library: Tracks,
    listed: Vec<LibraryTrack>,
    session: Session,
    cache: MediaCache,
    ctl: Controller,
    stop: Arc<AtomicBool>,
    render_thread: Option<JoinHandle<()>>,
    device: Option<CpalOutput>,
    /// How the render thread's real-time scheduling went (ADR 0038).
    realtime: Arc<RealTime>,
    /// Frames per device callback, as opened.
    device_buffer: Option<u32>,
    /// The output device's last reopen error, as logged (logged again only when it changes).
    device_error: Option<String>,
    command_log: File,
    logged: usize,
    /// Identifies this set in statuses and transition ids.
    session_id: String,
    /// `transitions.jsonl` (ADR 0027).
    transition_log: File,
    /// Transitions of the plan already recorded.
    recorded: usize,
    /// Records that could not be written.
    record_errors: u64,
    /// Ratings of this set's transitions.
    ratings: Ratings,
    /// Played and rated counts in the state directory before this set.
    counts_before: dj_server::FeedbackCounts,
    /// `feedback.jsonl`.
    feedback_log: File,
    /// `signals.jsonl`.
    signal_log: File,
    /// Auditions the next transition in the background (TX-04).
    auditions: crate::audition::Auditions,
    /// What audition measured of the transitions it settled, by spec: a played transition
    /// that was auditioned takes these numbers instead of being rendered again.
    audition_measures: HashMap<String, dj_audit::MeasuredTransition>,
    /// Audition results handed to the session so far (their request ids).
    audition_events: u64,
    /// Measurements taken from auditions, waiting to be written with the measurer's.
    audited_lines: Vec<crate::measure::MeasuredLine>,
    /// Measures each played transition in the background (FB-05).
    measurer: crate::measure::Measurer,
    snapshot_path: PathBuf,
    persist_every: Duration,
    last_persist: Instant,
    playing: Option<TrackId>,
    sr: u32,
    /// A timeline waiting for its tracks to load before it goes to the engine.
    waiting: Option<dj_core::timeline::Timeline>,
    /// Where waveforms are kept (ADR 0028).
    waveforms: crate::library::WaveformStore,
    /// What the API makes a track's detail from, when asked (PF-06).
    details: Arc<std::sync::Mutex<Details>>,
    /// Measurements of played transitions, by id (FB-05), for transition details.
    measured: HashMap<String, dj_server::MeasuredView>,
    /// What the transition details were last built from: revision, transitions started,
    /// measurements.
    details_built: Option<(u64, usize, usize)>,
    /// The set log (HU-20): played transitions, oldest first.
    set_log: Vec<dj_server::SetLogEntry>,
    /// The set log changed since it was last handed to the API.
    set_log_dirty: bool,
    /// The separator whose stems the set plays, when it has one (ST-04).
    stem_separator: Option<String>,
    /// Where the stems are read from, for the audition (TX-06).
    stem_source: Option<crate::library::StemSource>,
    /// Stem events sent to the session.
    stem_events: u64,
    /// The mashup map's job for tracks whose stems arrive mid-set (TX-07).
    mapper: Option<crate::mashup::Mapper>,
    /// When the separation job's priorities were last updated.
    stem_priority_at: Option<Instant>,
    /// Track details changed: the API's assets need handing over again.
    assets_dirty: bool,
    /// Tracks whose files left the folder (PF-03): not listed.
    gone: std::collections::BTreeSet<TrackId>,
    /// The pool changed since the API's library and assets were last replaced.
    pool_dirty: bool,
}

impl LiveSet {
    /// Plans the set and starts playing it.
    #[allow(clippy::print_stdout)]
    #[allow(clippy::too_many_arguments)] // each is one plain input; a struct would only rename them
    fn start(
        config: &Config,
        library: Tracks,
        mock: bool,
        first: Option<&str>,
        state_dir: &Path,
        resume: bool,
        db: &Path,
        jobs: Option<crate::jobs::Scheduler>,
    ) -> anyhow::Result<Self> {
        let snapshot_path = state_dir.join(SNAPSHOT_FILE);
        let waveforms = crate::library::WaveformStore {
            db: db.to_path_buf(),
            engine: config.engine.clone(),
            frames_per_point: config.visuals.frames_per_point,
        };
        let sr = config.engine.sample_rate_hz;
        let mut planner = Planner::new(library.plan.clone(), config);
        planner.add_mashups(&library.mashups);
        // Read before the planner moves into the session.
        let listed = dj_server::library_tracks(&library.plan, &planner, |id| library.name(id));
        let mut details = Details::new(config, &waveforms, library.stored.clone());
        details.add(&library.plan, &listed, &library);
        let details = Arc::new(std::sync::Mutex::new(details));
        let mut session = if resume && snapshot_path.exists() {
            let text = std::fs::read_to_string(&snapshot_path)?;
            let snapshot: Snapshot = serde_json::from_str(&text)
                .with_context(|| format!("reading {}", snapshot_path.display()))?;
            println!(
                "resuming {} at {:.1} s ({} tracks played before)",
                library.name(snapshot.current),
                snapshot.position_s,
                snapshot.history.len()
            );
            Session::resume(planner, config, &snapshot).context("resuming the session")?
        } else {
            let first = match first {
                Some(q) => Some(library.find(q).map_err(|e| anyhow::anyhow!(e))?),
                None => None,
            };
            Session::new(planner, config, first).context("starting the session")?
        };
        // The pool the set starts with, first in the log: a replay starts from it (PF-03).
        session.log_pool(library.plan.iter().map(|t| t.id).collect());
        // Commands already answered keep their answers across a restart (GW-06).
        session.remember(&read_log(&state_dir.join(COMMAND_LOG_FILE)));
        let command_log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join(COMMAND_LOG_FILE))
            .context("opening the command log")?;
        let transition_log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join(dj_server::record::TRANSITIONS_FILE))
            .context("opening the transition log")?;
        let feedback_log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join(dj_server::feedback::FEEDBACK_FILE))
            .context("opening the feedback log")?;
        let signal_log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(state_dir.join(dj_server::signals::SIGNALS_FILE))
            .context("opening the signal log")?;
        let mut cache = MediaCache::new(library.paths.clone(), sr, Some(waveforms.clone()));
        let (mut ctl, mut renderer, source) = live(&config.engine);
        if let Some(t) = session.update(0, 0) {
            let t = load_window(&mut session, &mut cache, t, 0, 0);
            ctl.send(prepare(&config.engine, t, cache.media())?)
                .map_err(|_| anyhow::anyhow!("timeline queue full"))?;
        }
        // Fill the ring before the device starts pulling, so the first callback is not short.
        renderer.pump();
        let stop = Arc::new(AtomicBool::new(false));
        let render_stop = Arc::clone(&stop);
        let realtime = Arc::new(RealTime::default());
        let render_realtime = Arc::clone(&realtime);
        let block = Duration::from_secs_f64(
            f64::from(config.engine.block_frames) / f64::from(config.engine.sample_rate_hz),
        );
        let render_thread = std::thread::Builder::new()
            .name("dj-render".into())
            .spawn(move || {
                // Real-time scheduling, set by the thread itself before its first block (ADR
                // 0038). Refused, it renders as an ordinary thread and the status counts it.
                if !crate::ffi::realtime::enter_time_constraint(
                    block,
                    block.mul_f64(REALTIME_COMPUTATION),
                    block,
                ) {
                    render_realtime.refused.fetch_add(1, Ordering::AcqRel);
                }
                let workgroup = (!mock)
                    .then(crate::ffi::realtime::join_output_workgroup)
                    .flatten();
                render_realtime
                    .in_workgroup
                    .store(workgroup.is_some(), Ordering::Release);
                renderer.run(&render_stop);
                drop(workgroup);
            })
            .context("starting the render thread")?;
        let (device, device_buffer) = if mock {
            spawn_mock(Box::new(source), sr, Arc::clone(&stop));
            (None, Some(MOCK_BUFFER_FRAMES))
        } else {
            let mut out = CpalOutput::new(sr, &config.engine.output);
            match out.start(Box::new(source)) {
                Ok(info) => {
                    log_device_format(&info, sr, "opened");
                    (Some(out), info.buffer_frames)
                }
                Err(e) => {
                    stop.store(true, Ordering::Release);
                    let _ = render_thread.join();
                    anyhow::bail!("opening the output device: {e}");
                }
            }
        };
        Ok(Self {
            config: config.clone(),
            library,
            listed,
            session,
            cache,
            ctl,
            stop,
            render_thread: Some(render_thread),
            device,
            realtime,
            device_buffer,
            device_error: None,
            command_log,
            logged: 0,
            session_id: session_id(),
            transition_log,
            recorded: 0,
            record_errors: 0,
            ratings: Ratings::new(),
            counts_before: dj_server::FeedbackCounts::read(state_dir),
            feedback_log,
            signal_log,
            auditions: crate::audition::Auditions::start(config, jobs.clone()),
            audition_measures: HashMap::new(),
            audition_events: 0,
            audited_lines: Vec::new(),
            measurer: crate::measure::Measurer::start(config, jobs),
            snapshot_path,
            persist_every: Duration::from_millis(u64::from(
                config.engine.output.persist_interval_ms,
            )),
            last_persist: Instant::now(),
            playing: None,
            sr,
            waiting: None,
            waveforms,
            details,
            measured: HashMap::new(),
            details_built: None,
            set_log: Vec::new(),
            set_log_dirty: true,
            stem_separator: None,
            stem_source: None,
            stem_events: 0,
            mapper: None,
            stem_priority_at: None,
            assets_dirty: false,
            gone: std::collections::BTreeSet::new(),
            pool_dirty: false,
        })
    }

    /// Starts separating the set's tracks in the background (ST-04) and has the set play the
    /// stems that are ready.
    fn start_stems(
        &mut self,
        common: &Common,
        db: &Path,
        jobs: crate::jobs::Scheduler,
    ) -> crate::stems::Separation {
        let models = crate::paths::models_dir(common.models.clone());
        let mut tracks = self.stem_tracks(None);
        tracks.sort_by(|a, b| a.path.cmp(&b.path));
        let ready: std::collections::HashSet<TrackId> = self
            .library
            .plan
            .iter()
            .filter(|t| t.has_stems)
            .map(|t| t.id)
            .collect();
        // The map's entries not stored yet are computed behind the set (TX-07).
        let mapper = crate::mashup::Mapper::start(&self.config, &models, db, Some(jobs.clone()));
        mapper.add(self.library.plan.clone(), ready.clone());
        self.mapper = Some(mapper);
        let sep = crate::stems::Separation::start(&self.config, &models, db, tracks, ready, jobs);
        if let Some(id) = sep.separator() {
            self.stem_separator = Some(id.to_owned());
            let source = crate::library::StemSource {
                store: sep.store().clone(),
                separator: id.to_owned(),
            };
            self.stem_source = Some(source.clone());
            self.cache.set_stem_source(
                source,
                u64::from(self.config.engine.memory.stems_mb) * 1_000_000,
            );
            let ids: Vec<TrackId> = self
                .library
                .plan
                .iter()
                .filter(|t| t.has_stems)
                .map(|t| t.id)
                .collect();
            self.mark_stems(&ids, true);
        }
        sep
    }

    /// The tracks (`only` these, when given) as the separation job takes them.
    fn stem_tracks(&self, only: Option<&[TrackId]>) -> Vec<crate::stems::StemTrack> {
        self.library
            .plan
            .iter()
            .filter(|t| only.is_none_or(|ids| ids.contains(&t.id)))
            .filter_map(|t| {
                Some(crate::stems::StemTrack {
                    id: t.id,
                    path: self.library.paths.get(&t.id)?.clone(),
                    beats: crate::stems::Beats::of(t),
                })
            })
            .collect()
    }

    /// Hands the separation job its priorities, and the session the tracks whose stems came
    /// or went (a logged input, ST-04).
    fn stems(&mut self, sep: &crate::stems::Separation) {
        if self
            .stem_priority_at
            .is_none_or(|t| t.elapsed() >= STEM_PRIORITY_EVERY)
        {
            self.stem_priority_at = Some(Instant::now());
            let plan = self.session.plan().order();
            let mut shortlist: Vec<TrackId> = Vec::new();
            for i in 0..self.session.plan().steps.len() {
                if let Some(list) = self.session.shortlist(i) {
                    shortlist.extend(list.entries.iter().map(|e| e.step.track));
                }
            }
            sep.set_priority(&plan, &shortlist);
        }
        let now = self.ctl.status().rendered;
        // The map's entries for stems that arrived (TX-07): a logged input, like the stems.
        let computed = self
            .mapper
            .as_ref()
            .map(crate::mashup::Mapper::poll)
            .unwrap_or_default();
        for fits in computed {
            self.stem_events += 1;
            self.session.command(
                Command {
                    caller: "stems".into(),
                    request_id: format!("mashups-{}", self.stem_events),
                    idempotency_key: None,
                    kind: CommandKind::MashupFits(fits),
                },
                now,
            );
        }
        let changes = sep.changes();
        if changes.is_empty() {
            return;
        }
        let (ready, gone): (Vec<_>, Vec<_>) = changes
            .into_iter()
            .partition(|c| matches!(c, crate::stems::Change::Ready(_)));
        let ids = |v: Vec<crate::stems::Change>| -> Vec<TrackId> {
            v.into_iter()
                .map(|c| match c {
                    crate::stems::Change::Ready(id) | crate::stems::Change::Gone(id) => id,
                })
                .collect()
        };
        for (list, kind) in [(ids(ready), true), (ids(gone), false)] {
            if list.is_empty() {
                continue;
            }
            self.stems_command(list.clone(), kind, now);
            self.mark_stems(&list, kind);
            if kind && let Some(m) = &self.mapper {
                m.add(self.library.plan.clone(), list.into_iter().collect());
            }
        }
    }

    /// Tells the session that `ids`' stems came (`ready`) or went: a logged input (ST-04).
    fn stems_command(&mut self, ids: Vec<TrackId>, ready: bool, now: u64) {
        self.stem_events += 1;
        self.session.command(
            Command {
                caller: "stems".into(),
                request_id: format!("stems-{}", self.stem_events),
                idempotency_key: None,
                kind: if ready {
                    CommandKind::StemsReady(ids)
                } else {
                    CommandKind::StemsGone(ids)
                },
            },
            now,
        );
    }

    /// The loader gave up `ids`' stems for this set (unreadable, over the stem budget, or not
    /// ready in time; ST-05): the set replans them without stems. They stay stored, so the
    /// track details still show them.
    #[allow(clippy::print_stdout)]
    fn stems_unusable(&mut self, ids: Vec<TrackId>, now: u64) {
        println!("playing {} tracks without their stems", ids.len());
        for t in &mut self.library.plan {
            if ids.contains(&t.id) {
                t.has_stems = false;
            }
        }
        self.stems_command(ids, false, now);
        if let Some(t) = self.session.update(now, self.ctl.status().quiet_samples) {
            self.waiting = Some(t);
        }
    }

    /// Track details say whether `ids` have stems, with their stem waveforms.
    fn mark_stems(&mut self, ids: &[TrackId], ready: bool) {
        let info = self
            .stem_separator
            .as_ref()
            .map(|sep| dj_server::WaveformInfo {
                key: crate::stems::waveform_key(&self.waveforms.key(), sep),
                lanes: vec![
                    dj_core::visuals::LaneKind::Drums,
                    dj_core::visuals::LaneKind::Bass,
                    dj_core::visuals::LaneKind::Vocals,
                    dj_core::visuals::LaneKind::Other,
                ],
            });
        // A pool change rebuilds the planner from these (PF-03): they keep what it knows.
        for t in &mut self.library.plan {
            if ids.contains(&t.id) {
                t.has_stems = ready;
            }
        }
        let mut details = lock(&self.details);
        for id in ids {
            if let Some(t) = details.tracks.get_mut(id) {
                t.has_stems = ready;
            }
            if ready && let Some(info) = &info {
                details.stem_waveforms.insert(*id, info.clone());
            } else {
                details.stem_waveforms.remove(id);
            }
        }
        drop(details);
        self.assets_dirty = true;
    }

    /// Tracks joined or left the pool (PF-03): the session replans with them (a new track can
    /// be chosen from the next transition on), and the API lists them.
    #[allow(clippy::print_stdout)]
    fn pool_changed(&mut self, added: Tracks, removed: Vec<TrackId>) -> Vec<TrackId> {
        let ids: Vec<TrackId> = added.plan.iter().map(|t| t.id).collect();
        self.cache
            .add_paths(added.paths.iter().map(|(id, p)| (*id, p.clone())));
        let with_stems: std::collections::HashSet<TrackId> = added
            .plan
            .iter()
            .filter(|t| t.has_stems)
            .map(|t| t.id)
            .collect();
        let new = self.library.extend(added);
        for t in &ids {
            self.gone.remove(t);
        }
        self.gone.extend(removed.iter().copied());
        let now = self.ctl.status().rendered;
        let ack = self.session.library_changed(
            self.library.plan.clone(),
            ids.clone(),
            removed.clone(),
            now,
        );
        if !ack.accepted {
            tracing::warn!("the pool did not change: {}", ack.message);
            return Vec::new();
        }
        // The map's entries of the tracks that joined, against the pool (TX-07).
        if let Some(m) = &self.mapper
            && !with_stems.is_empty()
        {
            m.add(self.library.plan.clone(), with_stems);
        }
        println!(
            "{}  {} tracks joined the set, {} left ({} in the pool)",
            clock(now as f64 / f64::from(self.sr)),
            ids.len(),
            removed.len(),
            self.session.pool_len()
        );
        let planner = self.session.planner();
        let library = &self.library;
        let shown: Vec<PlanTrack> = library
            .plan
            .iter()
            .filter(|t| !self.gone.contains(&t.id))
            .cloned()
            .collect();
        self.listed = dj_server::library_tracks(&shown, planner, |id| library.name(id));
        let fresh: Vec<PlanTrack> = library
            .plan
            .iter()
            .filter(|t| new.contains(&t.id) || ids.contains(&t.id))
            .cloned()
            .collect();
        lock(&self.details).add(&fresh, &self.listed, library);
        self.pool_dirty = true;
        ids
    }

    /// One control-loop iteration: replan, load, send timelines, log, persist.
    #[allow(clippy::print_stdout)]
    fn tick(&mut self) -> anyhow::Result<LiveStatus> {
        let status = self.ctl.status();
        let (now, quiet) = (status.rendered, status.quiet_samples);
        let began = Instant::now();
        if let Some(t) = self.session.update(now, quiet) {
            self.waiting = Some(t);
        }
        if began.elapsed() > SLOW_PLAN {
            tracing::warn!(
                "planning took {} ms (the status pauses meanwhile)",
                began.elapsed().as_millis()
            );
        }
        // Tracks load on the loader thread; a new timeline waits for its tracks while the
        // engine plays the one it has (which already reaches past the next transitions).
        // Tracks whose clips have stem lanes are loaded with their stems (ST-04).
        // Tracks whose clips move a stem are loaded with their stems over those spans
        // (ST-05); stems that cannot be ready in time or would not fit are given up, and the
        // set replans those tracks without them (a logged input).
        let needs = stem_needs(&self.session.window(now), self.sr);
        self.cache.want_stems(
            needs,
            now,
            (STEMS_READY_MARGIN_S * f64::from(self.sr)) as u64,
        );
        let mut failed = self.cache.request(&self.session.wanted(now));
        failed.extend(self.cache.poll());
        let unusable = self.cache.take_unusable_stems();
        if !unusable.is_empty() {
            self.stems_unusable(unusable, now);
        }
        if !failed.is_empty() {
            for (id, why) in failed {
                println!("leaving out a track that cannot be read: {why}");
                self.session.mark_unavailable(id, now);
            }
            if let Some(t) = self.session.update(now, quiet) {
                self.waiting = Some(t);
            }
            let _ = self.cache.request(&self.session.wanted(now));
        }
        if let Some(t) = self.waiting.take() {
            if self.cache.has_all(t.clips.iter().map(|c| c.media.track_id)) {
                match prepare(&self.config.engine, t, self.cache.media()) {
                    Ok(prepared) => {
                        if self.ctl.send(prepared).is_err() {
                            tracing::warn!("timeline queue full; will retry");
                        }
                    }
                    // Audio first: keep playing the timeline the engine has.
                    Err(e) => tracing::warn!("timeline not applied: {e}"),
                }
            } else {
                self.waiting = Some(t);
            }
        }
        self.ctl.collect();
        if let Some(out) = self.device.as_mut() {
            // A failure is logged once per distinct error, not at every paced retry (ADR 0044);
            // the Health sheet shows it while it lasts.
            match out.maintain() {
                Ok(Some(info)) => {
                    log_device_format(&info, self.sr, "reopened");
                    self.device_buffer = info.buffer_frames;
                    self.device_error = None;
                }
                Ok(None) => {}
                Err(e) => {
                    let e = e.to_string();
                    if self.device_error.as_deref() != Some(e.as_str()) {
                        tracing::warn!(
                            "output device: {e}; retrying, at most every {} s",
                            self.config.engine.output.reopen_retry_max_ms / 1000
                        );
                        self.device_error = Some(e);
                    } else {
                        tracing::debug!("output device: still failing: {e}");
                    }
                }
            }
        }
        for entry in &self.session.log()[self.logged..] {
            let written = serde_json::to_string(entry)
                .map_err(anyhow::Error::from)
                .and_then(|line| writeln!(self.command_log, "{line}").map_err(anyhow::Error::from));
            if let Err(e) = written {
                tracing::warn!("command log: {e}");
            }
            if let Some(line) = dj_server::signal_for_command(
                &self.session,
                &self.session_id,
                now,
                self.sr,
                entry,
                dj_server::record::unix_ms(),
            ) {
                append_line(&mut self.signal_log, &line, "signal log");
            }
        }
        self.logged = self.session.log().len();
        self.record_transitions(status.rendered);
        let (measured, stopped) = self
            .measurer
            .poll(status.rendered as f64 / f64::from(self.sr), status.xruns);
        for m in measured {
            match m {
                Ok(line) => self.take_measured(&line),
                Err(e) => tracing::warn!("measuring a transition: {e}"),
            }
        }
        for line in std::mem::take(&mut self.audited_lines) {
            self.take_measured(&line);
        }
        self.audition_tick(status.rendered, status.xruns);
        if let Some(why) = stopped {
            tracing::warn!("{why}");
            self.signal(dj_server::SignalKind::MeasuringStopped);
        }
        if self.last_persist.elapsed() >= self.persist_every {
            self.last_persist = Instant::now();
            if let Err(e) =
                write_atomic(&self.snapshot_path, &self.session.snapshot(status.rendered))
            {
                tracing::warn!("saving the session: {e}");
            }
        }
        let current = self.session.status(status.rendered).current;
        if self.playing != Some(current) {
            self.playing = Some(current);
            println!(
                "{}  now playing {}",
                clock(status.rendered as f64 / f64::from(self.sr)),
                self.library.name(current)
            );
        }
        Ok(status)
    }

    /// Tracks whose beats come from the signal-processing fallback rather than the model.
    fn without_beat_model(&self) -> u32 {
        self.library
            .plan
            .iter()
            .filter_map(|t| t.summary())
            .filter(|a| a.beat_tracker.starts_with("dsp"))
            .count() as u32
    }

    fn view(&self, status: &LiveStatus) -> StatusView {
        let rateable = self.rateable(status.rendered);
        let mut v = view(
            &self.session,
            status,
            &self.library,
            self.sr,
            &self.session_id,
            &self.ratings,
            &rateable,
        );
        v.feedback = dj_server::FeedbackCounts::with_set(
            &self.counts_before,
            self.recorded as u32,
            &self.ratings,
        );
        v.metrics.realtime_refused = self.realtime.refused.load(Ordering::Acquire);
        v.metrics.in_audio_workgroup = self.realtime.in_workgroup.load(Ordering::Acquire);
        v.metrics.device_buffer_frames = self.device_buffer;
        match self.device.as_ref().map(dj_engine::AudioOutput::status) {
            Some(out) => {
                v.metrics.device_rate_hz = out.open.map(|i| i.sample_rate_hz);
                v.metrics.device_channels = out.open.map(|i| i.channels);
                v.metrics.device_resampled = out.open.is_some_and(|i| i.resampled);
                v.metrics.device_error = out.open.is_none().then_some(out.error).flatten();
                v.metrics.device_reopens = out.reopens;
            }
            // The silent virtual device runs at the engine's rate, in stereo.
            None => {
                v.metrics.device_rate_hz = Some(self.sr);
                v.metrics.device_channels = Some(2);
            }
        }
        v.metrics.page_ins = crate::ffi::process_usage(std::process::id()).map_or(0, |u| u.pageins);
        (v.metrics.audio_bytes, v.metrics.stem_bytes) = self.cache.media().bytes();
        v.metrics.audio_budget_bytes = u64::from(self.config.engine.memory.mixes_mb) * 1_000_000;
        v.metrics.plan_ahead = self.session.plan_ahead() as u32;
        v
    }

    fn rateable(&self, now: u64) -> Vec<Rateable> {
        dj_server::rateable(
            &self.session,
            &self.session_id,
            status_sample(now, self.sr),
            self.sr,
            &self.config.feedback,
        )
    }

    /// A rating from the API (ADR 0027): checked, kept for the status, appended to
    /// `feedback.jsonl`.
    fn rate(&mut self, cmd: FeedbackCommand) -> Ack {
        let now = self.ctl.status().rendered;
        let rateable = self.rateable(now);
        let now_s = now as f64 / f64::from(self.sr);
        let result = self
            .ratings
            .rate(&cmd, &rateable, now_s, dj_server::record::unix_ms());
        let (accepted, message) = match result {
            Ok(line) => {
                if let Some(e) = self.set_log.iter_mut().find(|e| e.id == line.transition) {
                    e.rating = Some(dj_server::RatingView {
                        verdict: line.verdict,
                        reasons: line.reasons.clone(),
                    });
                    self.set_log_dirty = true;
                }
                let written = serde_json::to_string(&line)
                    .map_err(anyhow::Error::from)
                    .and_then(|l| writeln!(self.feedback_log, "{l}").map_err(anyhow::Error::from));
                match written {
                    Ok(()) => (true, "rated".to_owned()),
                    Err(e) => {
                        tracing::warn!("feedback log: {e}");
                        (false, format!("the rating could not be saved: {e}"))
                    }
                }
            }
            Err(why) => (false, why),
        };
        Ack {
            request_id: cmd.request_id,
            accepted,
            effective_at_s: None,
            message,
        }
    }

    /// The details of the transitions a screen may ask for (HU-05), when the plan, the
    /// running transition or the measurements changed since they were last built.
    fn transition_details(&mut self) -> Option<dj_server::api::TransitionMap> {
        let now = self.ctl.status().rendered;
        let started = self.session.transitions_started(now);
        let key = (
            self.session.status(now).revision,
            started,
            self.measured.len(),
        );
        if self.details_built == Some(key) {
            return None;
        }
        self.details_built = Some(key);
        let n = self.session.compiled().transitions.len();
        let keep_from = started.saturating_sub(1 + self.config.feedback.rateable as usize);
        let mut map = dj_server::api::TransitionMap::new();
        for i in keep_from..n {
            // Techniques for the next transition only (the first not started).
            if let Some(mut d) = self
                .session
                .transition_detail(i, &self.session_id, i == started)
            {
                d.measured = self.measured.get(&d.id).cloned();
                // Started: the style its record keeps, not the set's now (SH-10).
                if let Some(e) = self.set_log.iter().rev().find(|e| e.id == d.id) {
                    d.style = e.style;
                }
                map.insert(d.id.clone(), Arc::new(d));
            }
        }
        Some(map)
    }

    /// How the API serves this set's tracks (ADR 0028).
    fn assets(&self) -> dj_server::TrackAssets {
        let store = self.waveforms.clone();
        let lib: Arc<std::sync::Mutex<Option<dj_library::Library>>> =
            Arc::new(std::sync::Mutex::new(None));
        let key = store.key();
        let read_key = key.clone();
        let waveform: dj_server::Fetch = Arc::new(move |id| {
            let mut guard = lib.lock().ok()?;
            if guard.is_none() {
                *guard = dj_library::Library::open(&store.db).ok();
            }
            guard.as_ref()?.waveform(id, &read_key).ok().flatten()
        });
        let stem_key = self
            .stem_separator
            .as_ref()
            .map(|sep| crate::stems::waveform_key(&key, sep))
            .unwrap_or_default();
        let stem_store = self.waveforms.clone();
        let stem_read_key = stem_key.clone();
        let stem_lib: Arc<std::sync::Mutex<Option<dj_library::Library>>> =
            Arc::new(std::sync::Mutex::new(None));
        let stem_waveform: dj_server::Fetch = Arc::new(move |id| {
            let mut guard = stem_lib.lock().ok()?;
            if guard.is_none() {
                *guard = dj_library::Library::open(&stem_store.db).ok();
            }
            guard.as_ref()?.waveform(id, &stem_read_key).ok().flatten()
        });
        let paths = self.library.paths.clone();
        let (max, budget) = (
            self.config.visuals.max_art_bytes,
            self.config.visuals.art_cache_bytes,
        );
        type ArtCache = HashMap<TrackId, Option<Arc<Vec<u8>>>>;
        let cache: Arc<std::sync::Mutex<(ArtCache, u64)>> = Arc::default();
        let art: dj_server::Fetch = Arc::new(move |id| {
            if let Some(hit) = cache.lock().ok()?.0.get(&id).cloned() {
                return hit.map(|b| b.as_ref().clone());
            }
            let found = paths
                .get(&id)
                .and_then(|p| dj_analysis::decode::artwork(p, max))
                .map(Arc::new);
            let mut guard = cache.lock().ok()?;
            let size = found.as_ref().map_or(0, |b| b.len() as u64);
            if guard.1 + size > budget {
                guard.0.clear();
                guard.1 = 0;
            }
            guard.1 += size;
            guard.0.insert(id, found.clone());
            found.map(|b| b.as_ref().clone())
        });
        dj_server::TrackAssets {
            waveform_key: key,
            waveform: Some(waveform),
            stem_waveform: self.stem_separator.as_ref().map(|_| stem_waveform),
            stem_waveform_key: stem_key,
            art: Some(art),
            detail: Some(Details::fetch(&self.details)),
        }
    }

    /// A played transition's measurement: into the transition log, the set log and the
    /// details.
    fn take_measured(&mut self, line: &crate::measure::MeasuredLine) {
        append_line(&mut self.transition_log, line, "transition log");
        let c = &line.measured.scorecard;
        let view = dj_server::MeasuredView {
            passed: line.passed,
            hole_lu: c.hole_lu,
            jump_db: c.jump_db,
            beat_median_ms: c.beat_median_ms,
            failures: c.failures.clone(),
            mix_start_s: line.measured.mix_start_s,
            mix_lufs: line.measured.mix_momentary.clone(),
        };
        if let Some(e) = self.set_log.iter_mut().find(|e| e.id == line.id) {
            e.measured = Some(view.clone());
            self.set_log_dirty = true;
        }
        self.measured.insert(line.id.clone(), view);
    }

    /// Hands the next transition to the auditioner when it has not been settled, and the
    /// auditioner's results to the session (TX-04).
    fn audition_tick(&mut self, now: u64, xruns: u64) {
        let (done, stopped) = self.auditions.poll(xruns);
        for d in done {
            match d {
                Ok(done) => {
                    let o = &done.outcome;
                    tracing::info!(
                        "audition: {} renders in {:.2} s, {}{}",
                        o.tried.iter().filter(|t| t.rendered.is_some()).count(),
                        o.seconds,
                        o.step.transition.variant(),
                        if o.repaired() { " (repaired)" } else { "" }
                    );
                    // Its numbers, at times from the transition's start: a played transition
                    // that is this one takes them (moved to the set's times then).
                    if let (Some(m), Ok(key)) =
                        (o.measured(0.0), serde_json::to_string(&done.result.plays))
                    {
                        self.audition_measures.insert(key, m);
                    }
                    self.audition_events += 1;
                    let ack = self.session.command(
                        Command {
                            caller: "audition".into(),
                            request_id: format!("audition-{}", self.audition_events),
                            idempotency_key: None,
                            kind: CommandKind::Auditioned(Box::new(done.result)),
                        },
                        now,
                    );
                    if !ack.accepted {
                        tracing::info!("audition not applied: {}", ack.message);
                    }
                }
                Err(e) => tracing::warn!("auditioning a transition: {e}"),
            }
        }
        if let Some(why) = stopped {
            tracing::warn!("{why}");
        }
        if !self.config.planner.audition.enabled || self.auditions.stopped() {
            return;
        }
        let Some((i, plan, state, chosen, skip)) = self.session.audition_job(now) else {
            return;
        };
        if self.auditions.handed(&chosen) {
            return;
        }
        let Some(commit_s) = self.session.commit_at_s(i) else {
            return;
        };
        // The songs it touches must be loaded: the player's buffers, shared.
        let mut ids: Vec<TrackId> = plan.order().iter().rev().take(2).copied().collect();
        ids.push(chosen.track);
        let media: HashMap<TrackId, Arc<dj_engine::TrackBuffer>> = ids
            .iter()
            .filter_map(|id| self.cache.media().get(id).map(|b| (*id, b)))
            .collect();
        let (a, b) = (chosen.transition.outgoing, chosen.track);
        if !media.contains_key(&a) || !media.contains_key(&b) {
            return;
        }
        let tracks: Vec<PlanTrack> = ids
            .iter()
            .filter_map(|id| self.session.planner().track(*id).cloned())
            .collect();
        let vocal_lines = ids
            .iter()
            .filter_map(|id| self.library.vocals(*id).map(|(v, _)| (*id, v)))
            .collect();
        let now_s = now as f64 / f64::from(self.sr);
        let mashups = crate::mashup::kept_among(self.session.planner(), &ids);
        self.auditions.add(crate::audition::Job {
            mashups,
            deadline: crate::audition::deadline(&self.config, now_s, commit_s, skip.is_some()),
            plan,
            state,
            chosen,
            tracks,
            media,
            vocal_lines,
            stems: self.stem_source.clone(),
            skip,
        });
    }

    /// Appends a record for every transition that has started sounding since the last call.
    fn record_transitions(&mut self, now: u64) {
        let started = self.session.transitions_started(now);
        let library = &self.library;
        let describe = |id: TrackId| record_track(id, library);
        let ctx = RecordContext {
            session_id: &self.session_id,
            commit: crate::BUILD_COMMIT,
            track: &describe,
            at_unix_ms: dj_server::record::unix_ms(),
        };
        while self.recorded < started {
            let i = self.recorded;
            self.recorded += 1;
            let Some(record) = self.session.record(i, &ctx) else {
                continue;
            };
            self.set_log.push(dj_server::SetLogEntry {
                id: record.id.clone(),
                start_s: record.start_s,
                from: track_view(record.spec.outgoing, library),
                to: track_view(record.spec.incoming, library),
                template: record.spec.template,
                cause: record.cause,
                cost: record.cost,
                parts: record.cost_parts,
                predicted: record.predicted.map(|p| [p.hole_lu, p.jump_db]),
                rating: None,
                measured: None,
                style: record.style,
                link: record.spec.link.clone(),
            });
            self.set_log_dirty = true;
            // Auditioned as it played: its record takes the audition's numbers (TX-04).
            let auditioned = serde_json::to_string(&record.spec)
                .ok()
                .and_then(|k| self.audition_measures.remove(&k));
            if let (Some(m), Some(placed)) =
                (auditioned, self.session.compiled().transitions.get(i))
            {
                let measured = dj_audit::MeasuredTransition {
                    mix_start_s: m.mix_start_s + placed.start_s,
                    ..m
                };
                self.audited_lines.push(crate::measure::MeasuredLine {
                    kind: "measured".into(),
                    id: record.id.clone(),
                    recipe: record.recipe.clone(),
                    at_unix_ms: dj_server::record::unix_ms(),
                    passed: measured.scorecard.failures.is_empty(),
                    measured,
                });
            } else if let Some(placed) = self.session.compiled().transitions.get(i) {
                let ids = [placed.from, placed.to];
                let media = ids
                    .iter()
                    .filter_map(|id| self.cache.media().get(id).map(|b| (*id, b)))
                    .collect();
                let analyses = library
                    .plan
                    .iter()
                    .filter(|t| ids.contains(&t.id))
                    .filter_map(|t| t.analysis().map(|a| (t.id, a)))
                    .collect();
                self.measurer.add(crate::measure::Job {
                    id: record.id.clone(),
                    recipe: record.recipe.clone(),
                    timeline: record.timeline.clone(),
                    placed: placed.clone(),
                    media,
                    analyses,
                });
            }
            let written = serde_json::to_string(&record)
                .map_err(anyhow::Error::from)
                .and_then(|line| {
                    writeln!(self.transition_log, "{line}").map_err(anyhow::Error::from)
                });
            // Audio first: a record that cannot be written is logged, and the set plays on.
            if let Err(e) = written {
                self.record_errors += 1;
                tracing::warn!("transition record: {e}");
            }
        }
    }

    /// A command from the API: tracks are named by id or file name.
    fn api_command(&mut self, c: ApiCommand) -> Ack {
        let now = self.ctl.status().rendered;
        match resolve(&c.kind, &self.library) {
            Ok(kind) => self.session.command(
                Command {
                    caller: c.caller,
                    request_id: c.request_id,
                    idempotency_key: c.idempotency_key,
                    kind,
                },
                now,
            ),
            Err(e) => Ack {
                request_id: c.request_id,
                accepted: false,
                effective_at_s: None,
                message: e,
            },
        }
    }

    /// A line typed on the console. Returns false for `quit`.
    #[allow(clippy::print_stdout)]
    fn console_line(&mut self, line: &str, seq: &mut u64) -> bool {
        let now = self.ctl.status().rendered;
        match parse(line, &self.library) {
            Ok(None) => return false,
            Ok(Some(kind)) => {
                *seq += 1;
                let ack = self.session.command(
                    Command {
                        caller: "console".into(),
                        request_id: format!("console-{seq}"),
                        idempotency_key: None,
                        kind,
                    },
                    now,
                );
                let when = ack
                    .effective_at_s
                    .map(|t| {
                        format!(
                            " (at {}, in {:.0} s)",
                            clock(t),
                            t - now as f64 / f64::from(self.sr)
                        )
                    })
                    .unwrap_or_default();
                println!(
                    "{} {}{when}",
                    if ack.accepted { "ok:" } else { "refused:" },
                    ack.message
                );
                print_status(&self.session, now, &self.library);
            }
            Err(e) => println!("? {e}"),
        }
        true
    }

    /// Appends a signal that is not a command (stop, other music) to `signals.jsonl`.
    fn signal(&mut self, kind: dj_server::SignalKind) {
        let now = self.ctl.status().rendered;
        let line = dj_server::signal(
            &self.session,
            &self.session_id,
            now,
            self.sr,
            kind,
            dj_server::record::unix_ms(),
        );
        append_line(&mut self.signal_log, &line, "signal log");
    }

    /// Saves the session and stops the audio.
    #[allow(clippy::print_stdout)]
    fn stop(mut self) -> anyhow::Result<()> {
        self.signal(dj_server::SignalKind::Stop);
        let final_status = self.ctl.status();
        write_atomic(
            &self.snapshot_path,
            &self.session.snapshot(final_status.rendered),
        )?;
        self.stop.store(true, Ordering::Release);
        if let Some(mut out) = self.device.take() {
            let _ = out.stop();
        }
        if let Some(t) = self.render_thread.take() {
            let _ = t.join();
        }
        println!(
            "stopped at {}; xruns {}, resyncs {}",
            clock(final_status.rendered as f64 / f64::from(self.sr)),
            final_status.xruns,
            final_status.resyncs
        );
        Ok(())
    }
}

/// How often the separation job is told what the plan and shortlist hold.
const STEM_PRIORITY_EVERY: Duration = Duration::from_secs(1);

/// Stems not loaded this long before they are first played are given up, and the transition
/// is replanned without them (ST-05): output seconds.
const STEMS_READY_MARGIN_S: f64 = 1.0;

/// The stem windows `timeline` plays, per track (ST-05): every clip's, merged.
fn stem_needs(timeline: &dj_core::timeline::Timeline, sr: u32) -> Vec<crate::library::StemNeed> {
    let mut by_track: HashMap<TrackId, Vec<dj_engine::StemSpan>> = HashMap::new();
    for clip in &timeline.clips {
        let spans = dj_engine::stem_windows(clip, sr, u64::MAX);
        if !spans.is_empty() {
            by_track
                .entry(clip.media.track_id)
                .or_default()
                .extend(spans);
        }
    }
    by_track
        .into_iter()
        .map(|(id, mut spans)| {
            dj_engine::merge_spans(&mut spans);
            crate::library::StemNeed { id, spans }
        })
        .collect()
}

/// What the API makes a track's detail from (HU-02), made when asked from the track's
/// analysis (PF-06: a set keeps only a summary of every track, and a detail holds its beats,
/// bars and loudness overview).
struct Details {
    /// The set's tracks, as the planner was given them (stems as they are now).
    tracks: HashMap<TrackId, PlanTrack>,
    /// Their entries in the library listing, kept for a track that left the folder.
    listed: HashMap<TrackId, LibraryTrack>,
    /// The stem waveforms of the tracks with stems ready.
    stem_waveforms: HashMap<TrackId, dj_server::WaveformInfo>,
    /// Their files.
    paths: HashMap<TrackId, PathBuf>,
    /// The vocal lines of tracks whose analysis is held, where a source knew them.
    vocals: HashMap<TrackId, dj_server::VocalsView>,
    /// Where stored analyses are read from.
    stored: Option<Arc<crate::stored::StoredAnalyses>>,
    /// The waveform's key and lanes.
    waveform: dj_server::WaveformInfo,
    /// The planner's configuration (confidence thresholds, phrase length).
    config: dj_core::config::PlannerConfig,
}

impl Details {
    fn new(
        config: &Config,
        waveforms: &crate::library::WaveformStore,
        stored: Option<Arc<crate::stored::StoredAnalyses>>,
    ) -> Self {
        Self {
            tracks: HashMap::new(),
            listed: HashMap::new(),
            stem_waveforms: HashMap::new(),
            paths: HashMap::new(),
            vocals: HashMap::new(),
            stored,
            waveform: dj_server::WaveformInfo {
                key: waveforms.key(),
                lanes: vec![
                    dj_core::visuals::LaneKind::Low,
                    dj_core::visuals::LaneKind::Mid,
                    dj_core::visuals::LaneKind::High,
                ],
            },
            config: config.planner.clone(),
        }
    }

    /// Adds `tracks`, listed in `listed`, from `library`.
    fn add(&mut self, tracks: &[PlanTrack], listed: &[LibraryTrack], library: &Tracks) {
        // By id: finding each track's entry by formatting ids was quadratic (PF-06).
        let by_id: HashMap<&str, &LibraryTrack> =
            listed.iter().map(|l| (l.id.as_str(), l)).collect();
        for t in tracks {
            if let Some(entry) = by_id.get(t.id.to_string().as_str()) {
                self.listed.insert(t.id, (*entry).clone());
            }
            if let Some(p) = library.paths.get(&t.id) {
                self.paths.insert(t.id, p.clone());
            }
            if let (Some(lines), Some(source)) = (
                library.vocal_lines.get(&t.id),
                library.vocal_sources.get(&t.id),
            ) {
                self.vocals.insert(
                    t.id,
                    dj_server::VocalsView {
                        source: *source,
                        lines: lines.iter().map(|(a, b)| [*a, *b]).collect(),
                    },
                );
            }
            self.tracks.insert(t.id, t.clone());
        }
        if self.stored.is_none() {
            self.stored = library.stored.clone();
        }
    }

    /// `id`'s detail, made now.
    fn detail(state: &std::sync::Mutex<Self>, id: TrackId) -> Option<dj_server::TrackDetailView> {
        let (track, listed, stem_waveform, path, vocals, stored, waveform, config) = {
            let d = lock(state);
            (
                d.tracks.get(&id)?.clone(),
                d.listed.get(&id)?.clone(),
                d.stem_waveforms.get(&id).cloned(),
                d.paths.get(&id).cloned(),
                d.vocals.get(&id).cloned(),
                d.stored.clone(),
                d.waveform.clone(),
                d.config.clone(),
            )
        };
        // Read outside the lock: a stored analysis comes from the library.
        let (analysis, vocals) = match (track.is_stored(), &stored) {
            (true, Some(stored)) => match stored.read(id) {
                Some((loaded, source)) => {
                    let vocals = loaded.vocal_lines.zip(source).map(|(lines, source)| {
                        dj_server::VocalsView {
                            source,
                            lines: lines.iter().map(|(a, b)| [*a, *b]).collect(),
                        }
                    });
                    (Some(loaded.analysis), vocals)
                }
                None => (None, None),
            },
            _ => (track.analysis(), vocals),
        };
        let mut detail = dj_server::track_detail(
            &track,
            analysis.as_deref(),
            &config,
            listed,
            dj_server::DetailParts {
                waveform: Some(waveform),
                art: path.is_some(),
                vocals,
                name_words: path
                    .map(|p| dj_core::words::file_name_words(&p))
                    .unwrap_or_default(),
            },
        );
        detail.stem_waveform = stem_waveform;
        Some(detail)
    }

    /// The API's way to make a track's detail.
    fn fetch(state: &Arc<std::sync::Mutex<Self>>) -> dj_server::DetailFetch {
        let state = Arc::clone(state);
        Arc::new(move |id| Self::detail(&state, id).map(Arc::new))
    }
}

/// The details, whatever a panic elsewhere left them as.
fn lock(state: &std::sync::Mutex<Details>) -> std::sync::MutexGuard<'_, Details> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A replan slower than this is logged: the control loop publishes no status meanwhile.
const SLOW_PLAN: Duration = Duration::from_millis(100);

/// Loads the tracks `timeline` needs. A track whose file cannot be read is taken out of the
/// set and the plan is redone without it, so one missing file never ends a set.
#[allow(clippy::print_stdout)]
fn load_window(
    session: &mut Session,
    cache: &mut MediaCache,
    mut timeline: dj_core::timeline::Timeline,
    now: u64,
    quiet: u64,
) -> dj_core::timeline::Timeline {
    // Each round removes at least one track from the plan; a few rounds cover any burst.
    for _ in 0..8 {
        let failed = cache.ensure(&session.wanted(now));
        if failed.is_empty() {
            break;
        }
        for (id, why) in failed {
            println!("leaving out a track that cannot be read: {why}");
            session.mark_unavailable(id, now);
        }
        if let Some(t) = session.update(now, quiet) {
            timeline = t;
        }
    }
    timeline
}

/// Logs the format the output device runs at, and whether the engine's frames are converted.
fn log_device_format(info: &dj_engine::OutputInfo, engine_hz: u32, what: &str) {
    let conversion = if info.resampled {
        format!(", converted from the engine's {engine_hz} Hz")
    } else {
        String::new()
    };
    tracing::info!(
        "output device {what} at {} Hz, {} channels{conversion}",
        info.sample_rate_hz,
        info.channels
    );
}

/// Drives a mock device's callbacks at the real-time rate on its own thread.
/// Frames per callback of the silent virtual device.
pub(crate) const MOCK_BUFFER_FRAMES: u32 = 512;

/// The render thread's time-constraint policy asks for this share of each block's period
/// (one block) as processor time (ADR 0038). A block takes p99 128 µs of its 2,666 (PF-01).
pub(crate) const REALTIME_COMPUTATION: f64 = 0.5;

/// How the render thread's real-time scheduling went, written by the thread itself.
#[derive(Debug, Default)]
struct RealTime {
    /// Times the time-constraint policy was refused.
    refused: AtomicU64,
    /// Whether it joined the output device's audio workgroup.
    in_workgroup: AtomicBool,
}

pub(crate) fn spawn_mock(source: Box<dyn FrameSource>, sample_rate_hz: u32, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut device = MockOutput::new(sample_rate_hz, MOCK_BUFFER_FRAMES);
        if device.start(source).is_err() {
            return;
        }
        let period =
            Duration::from_secs_f64(f64::from(MOCK_BUFFER_FRAMES) / f64::from(sample_rate_hz));
        let start = Instant::now();
        let mut n = 0u32;
        while !stop.load(Ordering::Acquire) {
            device.callback();
            n += 1;
            let due = start + period * n;
            if let Some(wait) = due.checked_duration_since(Instant::now()) {
                std::thread::sleep(wait);
            }
        }
    });
}

/// The command log's entries, oldest first; a line that cannot be read is skipped (a log cut
/// short by a crash ends in half a line).
fn read_log(path: &Path) -> Vec<dj_server::LogEntry> {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
        .unwrap_or_default()
}

/// Appends `value` as one JSON line to `file`. A failure is logged: audio first, the set plays
/// on.
fn append_line(file: &mut File, value: &impl serde::Serialize, what: &str) {
    let written = serde_json::to_string(value)
        .map_err(anyhow::Error::from)
        .and_then(|line| writeln!(file, "{line}").map_err(anyhow::Error::from));
    if let Err(e) = written {
        tracing::warn!("{what}: {e}");
    }
}

/// Writes `value` as JSON to `path` atomically (temporary file, then rename).
fn write_atomic(path: &Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// A track named by id (64 hex digits) or file name.
fn track(query: &str, library: &Tracks) -> Result<TrackId, String> {
    if query.len() == 64
        && let Ok(d) = Digest::from_str(query)
    {
        let id = TrackId(d);
        if library.paths.contains_key(&id) {
            return Ok(id);
        }
    }
    library.find(query)
}

fn resolve(kind: &ApiKind, library: &Tracks) -> Result<CommandKind, String> {
    Ok(match kind {
        ApiKind::PlayNext { track: t } => CommandKind::PlayNext(track(t, library)?),
        ApiKind::PlaySoon { track: t, within } => CommandKind::PlaySoon {
            track: track(t, library)?,
            within: *within,
        },
        ApiKind::Skip => CommandKind::Skip,
        ApiKind::Status => CommandKind::Status,
        ApiKind::Take { track: t } => CommandKind::Take(track(t, library)?),
        ApiKind::Veto { track: t } => {
            CommandKind::Veto(t.as_deref().map(|t| track(t, library)).transpose()?)
        }
        ApiKind::Technique { template } => CommandKind::Technique(*template),
        ApiKind::Style { value } => {
            if !value.0.is_finite() {
                return Err("the style is a number from 0 to 1".to_owned());
            }
            CommandKind::Style(*value)
        }
    })
}

/// Identifies this process to API clients: start time and process id.
fn session_id() -> String {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{started:x}-{:x}", std::process::id())
}

/// A track as a transition record names it.
fn record_track(id: TrackId, library: &Tracks) -> dj_server::record::RecordTrack {
    let meta = library.meta.get(&id);
    let analysis = library
        .plan
        .iter()
        .find(|t| t.id == id)
        .and_then(|t| t.summary());
    dj_server::record::RecordTrack {
        id: id.to_string(),
        name: library.name(id),
        title: meta.and_then(|m| m.title.clone()),
        artist: meta.and_then(|m| m.artist.clone()),
        bpm: analysis.and_then(|a| a.bpm),
        key: analysis
            .as_ref()
            .and_then(|a| a.key.key)
            .map(|k| k.to_string()),
        key_confidence: analysis.as_ref().map(|a| a.key.confidence),
        key_code: analysis
            .as_ref()
            .and_then(|a| a.key.key)
            .map(|k| k.circle_position().open_key()),
        duration_s: meta.map_or(0.0, |m| m.duration_s),
    }
}

fn track_view(id: TrackId, library: &Tracks) -> TrackView {
    let meta = library.meta.get(&id);
    TrackView {
        id: id.to_string(),
        name: library.name(id),
        title: meta.and_then(|m| m.title.clone()),
        artist: meta.and_then(|m| m.artist.clone()),
    }
}

/// Rounds to `digits` decimal places.
fn round(x: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (x * k).round() / k
}

/// The API's view of the session and engine. Everything is computed at the rendered position
/// rounded to the status grid, so the set clock and the track position change together.
fn view(
    session: &Session,
    live: &LiveStatus,
    library: &Tracks,
    sr: u32,
    session_id: &str,
    ratings: &Ratings,
    rateable: &[Rateable],
) -> StatusView {
    let now = status_sample(live.rendered, sr);
    let st = session.status(now);
    let transitions = &session.compiled().transitions;
    let now_s = now as f64 / f64::from(sr);
    let transition_view = |i: usize| {
        let t = &transitions[i];
        let id = dj_server::record::transition_id(session_id, session.transition_number(i));
        TransitionView {
            rating: ratings.get(&id).cloned(),
            rateable_until_s: rateable.iter().find(|r| r.id == id).map(|r| r.until_s),
            id,
            recipe: session
                .plan()
                .steps
                .get(i)
                .map(|s| dj_server::record::recipe(&s.transition))
                .unwrap_or_default(),
            template: t.template,
            from: track_view(t.from, library),
            to: track_view(t.to, library),
            start_s: t.start_s,
            pivot_s: t.pivot_s,
            outgoing_end_s: t.outgoing_end_s,
            end_s: t.end_s,
            link: session
                .plan()
                .steps
                .get(i)
                .and_then(|s| s.transition.link.clone()),
        }
    };
    let running_index = st.transition.and_then(|(_, from, to, _)| {
        transitions
            .iter()
            .position(|t| t.from == from && t.to == to)
    });
    let transition = running_index.map(transition_view);
    // The latest transition already over, until another one starts.
    let started = session.transitions_started(now);
    let last_transition = started
        .checked_sub(1)
        .filter(|&i| running_index != Some(i) && transitions[i].outgoing_end_s <= now_s)
        .map(transition_view);
    let running = st.transition.map(|(_, from, to, _)| (from, to));
    let upcoming = transitions
        .iter()
        .enumerate()
        .filter(|(_, t)| is_upcoming(t, now_s, running))
        .map(|(i, _)| transition_view(i))
        .collect();
    let requests = st
        .requests
        .iter()
        .map(|(t, within)| RequestView {
            track: track_view(*t, library),
            within: *within,
        })
        .collect();
    StatusView {
        // Set by the API from its options.
        session_id: String::new(),
        now_s: round(now_s, 1),
        heard_s: round((live.played as f64 / f64::from(sr)).min(now_s), 3),
        revision: st.revision,
        playing: Some(PlayingView {
            track: track_view(st.current, library),
            position_s: st.position_s.map(|p| round(p, 2)),
            duration_s: library
                .meta
                .get(&st.current)
                .map(|m| round(m.duration_s, 2)),
            rate: st.position_s.and(st.rate).map(|r| round(r, 4)),
        }),
        transition,
        last_transition,
        upcoming,
        requests,
        pending_skip: st.pending_skip.and_then(|(_, to, start_s, _, sooner)| {
            transitions
                .iter()
                .position(|t| t.to == to && (t.start_s - start_s).abs() < 1e-9)
                .map(|i| PendingSkipView {
                    transition: transition_view(i),
                    sooner,
                })
        }),
        style: Some(st.style),
        // Filled in by the supervisor.
        library: LibraryStatus::default(),
        // Filled in by the live set.
        feedback: dj_server::FeedbackCounts::default(),
        metrics: MetricsView {
            xruns: live.xruns,
            ring_low_frames: live.ring_low_frames,
            ring_capacity_frames: live.ring_capacity_frames,
            render_p99_us: live.render_p99_us,
            render_max_us: live.render_max_us,
            block_budget_us: live.block_budget_us,
            limiter_reduction_db: live.limiter_reduction_db,
            output_lufs: (live.output_lufs * 10.0).round() / 10.0,
            output_peak_db: (live.output_peak_db * 10.0).round() / 10.0,
            resyncs: live.resyncs,
            plan_errors: st.errors,
            dropped_timelines: live.dropped_timelines,
            // Filled in by the live set.
            ..MetricsView::default()
        },
    }
}

/// Whether a transition is still to come at `now_s`. A transition is committed up to half a
/// second before it starts; from then on it is the running one, never also listed as next.
fn is_upcoming(
    t: &dj_planner::PlacedTransition,
    now_s: f64,
    running: Option<(TrackId, TrackId)>,
) -> bool {
    t.start_s > now_s && running != Some((t.from, t.to))
}

/// A console line: `Ok(None)` means quit.
fn parse(line: &str, library: &Tracks) -> Result<Option<CommandKind>, String> {
    let mut words = line.split_whitespace();
    let Some(verb) = words.next() else {
        return Ok(Some(CommandKind::Status));
    };
    let rest: Vec<&str> = words.collect();
    match verb {
        "quit" | "exit" => Ok(None),
        "skip" => Ok(Some(CommandKind::Skip)),
        "status" => Ok(Some(CommandKind::Status)),
        "next" if !rest.is_empty() => Ok(Some(CommandKind::PlayNext(track(
            &rest.join(" "),
            library,
        )?))),
        "soon" if !rest.is_empty() => {
            let (name, within) = match rest.last().and_then(|w| w.parse::<u32>().ok()) {
                Some(n) if rest.len() > 1 => (rest[..rest.len() - 1].join(" "), Some(n)),
                _ => (rest.join(" "), None),
            };
            Ok(Some(CommandKind::PlaySoon {
                track: track(&name, library)?,
                within,
            }))
        }
        "take" if !rest.is_empty() => Ok(Some(CommandKind::Take(track(&rest.join(" "), library)?))),
        "veto" if rest.is_empty() => Ok(Some(CommandKind::Veto(None))),
        "veto" => Ok(Some(CommandKind::Veto(Some(track(
            &rest.join(" "),
            library,
        )?)))),
        _ => Err(
            "commands: next <track> | soon <track> [n] | take <track> | veto [track] | skip | \
             status | quit"
                .into(),
        ),
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

#[allow(clippy::print_stdout)]
fn print_status(session: &Session, now: u64, library: &Tracks) {
    let st = session.status(now);
    if let Some((template, from, to, out)) = st.transition {
        println!(
            "  mixing {} -> {} ({template:?}, {} out at {})",
            library.name(from),
            library.name(to),
            library.name(from),
            clock(out)
        );
    } else {
        println!("  playing {}", library.name(st.current));
    }
    for (template, track, at) in st.upcoming.iter().take(3) {
        println!("  {}  {template:?} -> {}", clock(*at), library.name(*track));
    }
}

#[cfg(test)]
mod tests {
    use dj_core::ids::Digest;
    use dj_core::transition::TemplateKind;

    use super::*;

    fn placed(from: &str, to: &str, start_s: f64) -> dj_planner::PlacedTransition {
        dj_planner::PlacedTransition {
            template: TemplateKind::EchoOut,
            from: TrackId(Digest::of_bytes(from.as_bytes())),
            to: TrackId(Digest::of_bytes(to.as_bytes())),
            start_s,
            pivot_s: start_s + 4.0,
            outgoing_end_s: start_s + 8.0,
            end_s: start_s + 12.0,
            predicted: None,
            predicted_bass_clash_beats: None,
            declares: Default::default(),
            clips: Vec::new(),
        }
    }

    #[test]
    fn the_running_transition_is_not_also_upcoming() {
        let ab = placed("a", "b", 10.3);
        let bc = placed("b", "c", 60.0);
        let running = Some((ab.from, ab.to));
        // Committed 0.5 s ahead: it starts after `now` but is already the running one.
        assert!(!is_upcoming(&ab, 10.0, running));
        assert!(is_upcoming(&ab, 10.0, None));
        assert!(is_upcoming(&bc, 10.0, running));
        assert!(!is_upcoming(&bc, 61.0, None));
    }
}

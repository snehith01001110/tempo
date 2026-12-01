//! `dj play` and `dj serve`: a live set on the output device, steered from the console and/or
//! the HTTP API, with the session saved every second and resumable after a restart.

use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_core::ids::{Digest, TrackId};
use dj_engine::{AudioOutput, CpalOutput, FrameSource, LiveStatus, MockOutput, live, prepare};
use dj_planner::Planner;
use dj_server::{
    ApiKind, ApiOptions, Command, CommandKind, MetricsView, PlayingView, RequestView, Session,
    Snapshot, StatusView, TrackView, TransitionView, UiFiles, status_sample,
};

use crate::analyze::{Common, load_config};
use crate::library::{MediaCache, Tracks, tracks};

/// `dj play`.
#[derive(Debug, Args)]
pub(crate) struct PlayArgs {
    /// Folder of audio files.
    pub(crate) dir: PathBuf,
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
}

/// How often the control loop runs.
const TICK: Duration = Duration::from_millis(20);
const SNAPSHOT_FILE: &str = "session.json";
const COMMAND_LOG_FILE: &str = "commands.jsonl";

/// Where and what the API serves.
struct Api {
    listen: SocketAddr,
    ui: Option<UiFiles>,
    allow_hosts: Vec<String>,
    allow_origins: Vec<String>,
}

pub(crate) fn run(args: PlayArgs) -> anyhow::Result<ExitCode> {
    run_live(&args, None, true)
}

pub(crate) fn serve(args: ServeArgs) -> anyhow::Result<ExitCode> {
    // Before analysis, which can take minutes: a wrong directory fails at once.
    let ui = match &args.ui {
        Some(dir) => {
            let files = UiFiles::load(dir)
                .with_context(|| format!("loading the UI from {}", dir.display()))?;
            Some(files)
        }
        None => None,
    };
    let api = Api {
        listen: args.listen,
        ui,
        allow_hosts: args.allow_hosts,
        allow_origins: args.allow_origins,
    };
    run_live(&args.play, Some(api), args.console)
}

/// Drives a mock device's callbacks at the real-time rate on its own thread.
fn spawn_mock(source: Box<dyn FrameSource>, sample_rate_hz: u32, stop: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        let mut device = MockOutput::new(sample_rate_hz, 512);
        if device.start(source).is_err() {
            return;
        }
        let period = Duration::from_secs_f64(512.0 / f64::from(sample_rate_hz));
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

/// Writes `value` as JSON to `path` atomically (temporary file, then rename).
fn write_atomic(path: &Path, value: &impl serde::Serialize) -> anyhow::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[allow(clippy::print_stdout)] // the operator's console
fn run_live(args: &PlayArgs, api: Option<Api>, console: bool) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let library = tracks(&args.dir, &args.common, args.workers, &config)?;
    let state_dir = args.state_dir.clone().unwrap_or_else(crate::paths::dj_home);
    std::fs::create_dir_all(&state_dir)
        .with_context(|| format!("creating {}", state_dir.display()))?;
    let snapshot_path = state_dir.join(SNAPSHOT_FILE);
    let sr = config.engine.sample_rate_hz;
    let planner = Planner::new(library.plan.clone(), &config);
    // Read before the planner moves into the session.
    let listed = dj_server::library_tracks(&library.plan, &planner, |id| library.name(id));
    let mut session = if args.resume && snapshot_path.exists() {
        let text = std::fs::read_to_string(&snapshot_path)?;
        let snapshot: Snapshot = serde_json::from_str(&text)
            .with_context(|| format!("reading {}", snapshot_path.display()))?;
        println!(
            "resuming {} at {:.1} s ({} tracks played before)",
            library.name(snapshot.current),
            snapshot.position_s,
            snapshot.history.len()
        );
        Session::resume(planner, &config, &snapshot).context("resuming the session")?
    } else {
        let first = match &args.first {
            Some(q) => Some(library.find(q).map_err(|e| anyhow::anyhow!(e))?),
            None => None,
        };
        Session::new(planner, &config, first).context("starting the session")?
    };
    let mut command_log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(state_dir.join(COMMAND_LOG_FILE))
        .context("opening the command log")?;
    let mut logged = 0usize;
    let mut cache = MediaCache::new(library.paths.clone(), sr);
    let (mut ctl, mut renderer, source) = live(&config.engine);
    if let Some(t) = session.update(0, 0) {
        cache.ensure(&session.wanted(0))?;
        ctl.send(prepare(&config.engine, t, cache.media())?)
            .map_err(|_| anyhow::anyhow!("timeline queue full"))?;
    }
    // Fill the ring before the device starts pulling, so the first callback is not short.
    renderer.pump();
    let stop = Arc::new(AtomicBool::new(false));
    let render_stop = Arc::clone(&stop);
    let render_thread = std::thread::Builder::new()
        .name("dj-render".into())
        .spawn(move || renderer.run(&render_stop))
        .context("starting the render thread")?;
    let mut device: Option<CpalOutput> = None;
    if args.mock {
        spawn_mock(Box::new(source), sr, Arc::clone(&stop));
    } else {
        let retry = Duration::from_millis(u64::from(config.engine.output.reopen_retry_ms));
        let mut out = CpalOutput::new(sr, retry);
        out.start(Box::new(source))
            .map_err(|e| anyhow::anyhow!("opening the output device: {e}"))?;
        device = Some(out);
    }
    let mut api = match api {
        Some(Api {
            listen: addr,
            ui,
            allow_hosts,
            allow_origins,
        }) => {
            let with_ui = ui.is_some();
            let options = ApiOptions {
                session_id: session_id(),
                library: listed,
                ui,
                allow_hosts,
                allow_origins,
            };
            let (server, link) =
                dj_server::serve(addr, options).with_context(|| format!("listening on {addr}"))?;
            println!("API on http://{}/v1/", server.addr());
            if with_ui {
                println!("UI on http://{}/", server.addr());
            }
            Some((server, link))
        }
        None => None,
    };
    let (lines_tx, lines) = mpsc::channel::<String>();
    if console {
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if lines_tx.send(line).is_err() {
                    break;
                }
            }
        });
        println!("commands: next <track> | soon <track> [n] | skip | status | quit");
    }
    let persist_every = Duration::from_millis(u64::from(config.engine.output.persist_interval_ms));
    let mut last_persist = Instant::now();
    let started = Instant::now();
    let mut seq = 0u64;
    let mut playing = None;
    'run: loop {
        while let Ok(line) = lines.try_recv() {
            let now = ctl.status().rendered;
            match parse(&line, &library) {
                Ok(None) => break 'run,
                Ok(Some(kind)) => {
                    seq += 1;
                    let ack = session.command(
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
                                t - now as f64 / f64::from(sr)
                            )
                        })
                        .unwrap_or_default();
                    println!(
                        "{} {}{when}",
                        if ack.accepted { "ok:" } else { "refused:" },
                        ack.message
                    );
                    print_status(&session, now, &library);
                }
                Err(e) => println!("? {e}"),
            }
        }
        if let Some((_, link)) = api.as_mut() {
            while let Some(req) = link.try_recv() {
                let now = ctl.status().rendered;
                let c = req.command;
                let ack = match resolve(&c.kind, &library) {
                    Ok(kind) => session.command(
                        Command {
                            caller: c.caller,
                            request_id: c.request_id,
                            idempotency_key: c.idempotency_key,
                            kind,
                        },
                        now,
                    ),
                    Err(e) => dj_server::Ack {
                        request_id: c.request_id,
                        accepted: false,
                        effective_at_s: None,
                        message: e,
                    },
                };
                let _ = req.reply.send(ack);
            }
        }
        let status = ctl.status();
        if let Some(t) = session.update(status.rendered, status.quiet_samples) {
            cache.ensure(&session.wanted(status.rendered))?;
            if ctl
                .send(prepare(&config.engine, t, cache.media())?)
                .is_err()
            {
                tracing::warn!("timeline queue full; will retry");
            }
        }
        ctl.collect();
        if let Some(out) = device.as_mut()
            && let Err(e) = out.maintain()
        {
            tracing::warn!("output device: {e}");
        }
        if let Some((_, link)) = api.as_ref() {
            link.publish(view(&session, &status, &library, sr));
        }
        for entry in &session.log()[logged..] {
            let written = serde_json::to_string(entry)
                .map_err(anyhow::Error::from)
                .and_then(|line| writeln!(command_log, "{line}").map_err(anyhow::Error::from));
            if let Err(e) = written {
                tracing::warn!("command log: {e}");
            }
        }
        logged = session.log().len();
        if last_persist.elapsed() >= persist_every {
            last_persist = Instant::now();
            if let Err(e) = write_atomic(&snapshot_path, &session.snapshot(status.rendered)) {
                tracing::warn!("saving the session: {e}");
            }
        }
        let current = session.status(status.rendered).current;
        if playing != Some(current) {
            playing = Some(current);
            println!(
                "{}  now playing {}",
                clock(status.rendered as f64 / f64::from(sr)),
                library.name(current)
            );
        }
        if args
            .seconds
            .is_some_and(|s| started.elapsed().as_secs_f64() >= s)
        {
            break;
        }
        std::thread::sleep(TICK);
    }
    let final_status = ctl.status();
    write_atomic(&snapshot_path, &session.snapshot(final_status.rendered))?;
    drop(api);
    stop.store(true, Ordering::Release);
    if let Some(mut out) = device {
        let _ = out.stop();
    }
    let _ = render_thread.join();
    println!(
        "stopped at {}; xruns {}, resyncs {}",
        clock(final_status.rendered as f64 / f64::from(sr)),
        final_status.xruns,
        final_status.resyncs
    );
    Ok(ExitCode::SUCCESS)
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
    })
}

/// Identifies this process to API clients: start time and process id.
fn session_id() -> String {
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{started:x}-{:x}", std::process::id())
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
fn view(session: &Session, live: &LiveStatus, library: &Tracks, sr: u32) -> StatusView {
    let now = status_sample(live.rendered, sr);
    let st = session.status(now);
    let transitions = &session.compiled().transitions;
    let now_s = now as f64 / f64::from(sr);
    let transition = st.transition.map(|(template, from, to, out)| {
        let start = transitions
            .iter()
            .find(|t| t.from == from && t.to == to)
            .map_or(0.0, |t| t.start_s);
        TransitionView {
            template,
            from: track_view(from, library),
            to: track_view(to, library),
            start_s: start,
            outgoing_end_s: out,
        }
    });
    let running = st.transition.map(|(_, from, to, _)| (from, to));
    let upcoming = transitions
        .iter()
        .filter(|t| is_upcoming(t, now_s, running))
        .map(|t| TransitionView {
            template: t.template,
            from: track_view(t.from, library),
            to: track_view(t.to, library),
            start_s: t.start_s,
            outgoing_end_s: t.outgoing_end_s,
        })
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
        revision: st.revision,
        playing: Some(PlayingView {
            track: track_view(st.current, library),
            position_s: st.position_s.map(|p| round(p, 2)),
            duration_s: library
                .meta
                .get(&st.current)
                .map(|m| round(m.duration_s, 2)),
        }),
        transition,
        upcoming,
        requests,
        metrics: MetricsView {
            xruns: live.xruns,
            ring_low_frames: live.ring_low_frames,
            ring_capacity_frames: live.ring_capacity_frames,
            render_p99_us: live.render_p99_us,
            render_max_us: live.render_max_us,
            block_budget_us: live.block_budget_us,
            limiter_reduction_db: live.limiter_reduction_db,
            resyncs: live.resyncs,
            plan_errors: st.errors,
            dropped_timelines: live.dropped_timelines,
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
        _ => Err("commands: next <track> | soon <track> [n] | skip | status | quit".into()),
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

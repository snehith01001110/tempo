//! `dj play`: a live set on the default output device, steered from stdin.

use std::io::BufRead;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::Args;
use dj_engine::{AudioOutput, CpalOutput, FrameSource, MockOutput, live, prepare};
use dj_planner::Planner;
use dj_server::{Command, CommandKind, Session};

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
}

/// How often the control loop runs.
const TICK: Duration = Duration::from_millis(20);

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

#[allow(clippy::print_stdout)] // the operator's console
pub(crate) fn run(args: PlayArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let library = tracks(&args.dir, &args.common, args.workers, &config)?;
    let first = match &args.first {
        Some(q) => Some(library.find(q).map_err(|e| anyhow::anyhow!(e))?),
        None => None,
    };
    let sr = config.engine.sample_rate_hz;
    let planner = Planner::new(library.plan.clone(), &config);
    let mut session = Session::new(planner, &config, first).context("starting the session")?;
    let mut cache = MediaCache::new(library.paths.clone(), sr);
    let (mut ctl, mut renderer, source) = live(&config.engine);
    // The first timeline before anything plays.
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
    let (lines_tx, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if lines_tx.send(line).is_err() {
                break;
            }
        }
    });
    println!("commands: next <track> | soon <track> [n] | skip | status | quit");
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
        let status = ctl.status();
        if let Some(t) = session.update(status.rendered, status.quiet_samples) {
            cache.ensure(&session.wanted(status.rendered))?;
            if let Err(_full) = ctl.send(prepare(&config.engine, t, cache.media())?) {
                tracing::warn!("timeline queue full; will retry");
            }
        }
        ctl.collect();
        if let Some(out) = device.as_mut()
            && let Err(e) = out.maintain()
        {
            tracing::warn!("output device: {e}");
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
    stop.store(true, Ordering::Release);
    if let Some(mut out) = device {
        let _ = out.stop();
    }
    let _ = render_thread.join();
    let status = ctl.status();
    println!(
        "stopped at {}; xruns {}, resyncs {}",
        clock(status.rendered as f64 / f64::from(sr)),
        status.xruns,
        status.resyncs
    );
    Ok(ExitCode::SUCCESS)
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
        "next" if !rest.is_empty() => {
            Ok(Some(CommandKind::PlayNext(library.find(&rest.join(" "))?)))
        }
        "soon" if !rest.is_empty() => {
            let (name, within) = match rest.last().and_then(|w| w.parse::<u32>().ok()) {
                Some(n) if rest.len() > 1 => (rest[..rest.len() - 1].join(" "), Some(n)),
                _ => (rest.join(" "), None),
            };
            Ok(Some(CommandKind::PlaySoon {
                track: library.find(&name)?,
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

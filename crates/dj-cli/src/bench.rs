//! `dj bench`: the performance numbers every M10 ticket is judged by (PF-01), measured the
//! same way each time, written to `bench.json`, and checked against the budgets below.
//!
//! The set it measures is a folder made by `scripts/perf-set` (synthetic fixtures made long,
//! encoded as MP3, AAC and FLAC): `dj-fixtures` is never a dependency of this binary, so the
//! bench reads a folder rather than rendering one. Processes are measured from outside
//! (`ps`), as the operator's machine would see them.

use std::collections::BTreeMap;
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use anyhow::Context;
use clap::{Args, ValueEnum};
use dj_core::ids::TrackId;
use dj_core::stems::{Stem, StemAudio};
use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef, StemLanes,
    TIMELINE_SCHEMA_VERSION, Timeline, WarpAnchor, WarpMap,
};
use serde::Serialize;

/// Idle memory, no folder, MB.
pub(crate) const IDLE_MB: f64 = 50.0;
/// Playing 4-minute tracks without stems: steady memory, MB.
pub(crate) const PLAYING_STEADY_MB: f64 = 400.0;
/// Playing 4-minute tracks without stems: peak memory, MB.
pub(crate) const PLAYING_PEAK_MB: f64 = 600.0;
/// Playing 4-minute tracks with stems: steady memory, MB (ST-05).
pub(crate) const PLAYING_STEMS_STEADY_MB: f64 = 1_200.0;
/// Playing 4-minute tracks with stems: peak memory, MB (ST-05).
pub(crate) const PLAYING_STEMS_PEAK_MB: f64 = 1_500.0;
/// Longest the stems pass waits for the set's stems to be stored.
const STEMS_READY_S: f64 = 600.0;
/// Analysis: peak memory of one worker at any track length up to 15 minutes, MB.
pub(crate) const ANALYSIS_WORKER_MB: f64 = 700.0;
/// Analysis throughput with the full model and nothing playing, tracks a minute (dev Mac).
pub(crate) const ANALYSIS_TRACKS_PER_MIN: f64 = 8.0;
/// Warm start to first audio, seconds (107 tracks; the bench set is smaller).
pub(crate) const WARM_START_S: f64 = 2.0;
/// Cold start to first audio on the dev Mac, seconds.
pub(crate) const COLD_START_S: f64 = 30.0;
/// The worst render block as a share of its real-time budget.
pub(crate) const RENDER_WORST_SHARE: f64 = 0.25;
/// Everything the app runs while a set plays (the engine and one heavy job), MB.
pub(crate) const EVERYTHING_PLAYING_MB: f64 = 2_700.0;
/// Longest a second folder is watched being analysed behind the playing set (PF-07).
const QUEUED_ANALYSIS_S: f64 = 420.0;
/// Auditioning four candidates of one transition, CPU seconds (TX-04).
pub(crate) const AUDITION_FOUR_CPU_S: f64 = 6.0;
/// Separating a 4-minute song into stems on the dev Mac, seconds (ST-02).
pub(crate) const SEPARATION_S: f64 = 60.0;
/// Separating a 4-minute song: peak memory of the process, MB (ST-02).
pub(crate) const SEPARATION_MB: f64 = 1500.0;

/// What to measure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Part {
    /// `serve --mock` for 230 s with two skips: memory, render blocks, underruns.
    Playback,
    /// `analyze` at 1, 4 and the default workers, and the long tracks alone.
    Analysis,
    /// Cold and warm time to first audio.
    Startup,
    /// Libraries of 5,000 and 20,000 tracks.
    Scale,
    /// Render blocks of the engine in process.
    Engine,
    /// Separating one 4-minute song into stems (personal build only, ADR 0024).
    Separation,
    /// Auditioning four candidates of each transition of a set (TX-04).
    Audition,
    /// Every part.
    All,
}

/// `dj bench`.
#[derive(Debug, Args)]
pub(crate) struct BenchArgs {
    /// What to measure.
    pub(crate) what: Part,
    /// The set: a folder made by `scripts/perf-set`.
    #[arg(long)]
    pub(crate) set: PathBuf,
    /// Where to write `bench.json` and the scratch libraries (created if needed).
    #[arg(long)]
    pub(crate) out: PathBuf,
    /// Model directory (the full model for analysis numbers).
    #[arg(long, default_value = "models")]
    pub(crate) models: PathBuf,
    /// Seconds of playback to measure (the protocol is 230).
    #[arg(long, default_value_t = 230.0)]
    pub(crate) seconds: f64,
    /// Exit non-zero when a measured budget is missed.
    #[arg(long)]
    pub(crate) check: bool,
    /// Minutes of output the `engine` part renders (the budget's protocol is 30).
    #[arg(long, default_value_t = 30.0)]
    pub(crate) engine_minutes: f64,
    /// Minutes the `engine` part also plays its four decks through the live renderer's ring,
    /// for the ring's low-water mark (before the timed blocks).
    #[arg(long, default_value_t = 5.0)]
    pub(crate) engine_ring_minutes: f64,
}

/// One budget's verdict.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Verdict {
    /// What is measured.
    what: String,
    /// The budget, in words.
    budget: String,
    /// The measured value, in words; "not built" when its feature does not exist yet.
    measured: String,
    /// Met (`None` when not measurable yet).
    met: Option<bool>,
}

#[derive(Default, Serialize)]
struct Report {
    load_before: String,
    load_after: String,
    parts: BTreeMap<String, serde_json::Value>,
    verdicts: Vec<Verdict>,
}

impl Report {
    fn verdict(&mut self, what: &str, budget: &str, measured: String, met: Option<bool>) {
        self.verdicts.push(Verdict {
            what: what.into(),
            budget: budget.into(),
            measured,
            met,
        });
    }

    /// A budget whose feature is not in this build.
    #[cfg(not(feature = "research-models"))]
    fn not_built(&mut self, what: &str, budget: &str) {
        self.verdict(what, budget, "not built".into(), None);
    }

    /// A budget whose feature exists but whose measurement this bench does not make yet.
    fn not_measured(&mut self, what: &str, budget: &str) {
        self.verdict(what, budget, "not measured yet".into(), None);
    }
}

fn load() -> String {
    Command::new("uptime")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| {
            s.split("load averages:")
                .nth(1)
                .map(|x| x.trim().to_owned())
        })
        .unwrap_or_default()
}

/// Resident memory of `pid` and of every process descended from it, MB: (own, descendants).
fn rss_mb(pid: u32) -> (f64, Vec<f64>) {
    let Ok(out) = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid=,rss="])
        .output()
    else {
        return (0.0, Vec::new());
    };
    let rows: Vec<(u32, u32, f64)> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace().map(str::parse::<u64>);
            match (it.next(), it.next(), it.next()) {
                (Some(Ok(p)), Some(Ok(pp)), Some(Ok(r))) => {
                    Some((p as u32, pp as u32, r as f64 / 1024.0))
                }
                _ => None,
            }
        })
        .collect();
    let own = rows.iter().find(|r| r.0 == pid).map_or(0.0, |r| r.2);
    let mut kids = Vec::new();
    let mut frontier = vec![pid];
    while let Some(p) = frontier.pop() {
        for r in rows.iter().filter(|r| r.1 == p) {
            kids.push(r.2);
            frontier.push(r.0);
        }
    }
    (own, kids)
}

/// The API token the engines this bench starts are given (`DJ_API_TOKEN`): the bench runs
/// them with the token on, as the app does (RL-05).
fn bench_token() -> anyhow::Result<&'static str> {
    static TOKEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if let Some(t) = TOKEN.get() {
        return Ok(t);
    }
    let made = dj_server::auth::ApiToken::generate().context("making the API token")?;
    Ok(TOKEN.get_or_init(|| made.as_str().to_owned()))
}

fn http(addr: &str, method: &str, path: &str, body: &str) -> anyhow::Result<String> {
    let token = bench_token()?;
    let mut s = std::net::TcpStream::connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned())
}

fn status(addr: &str) -> Option<serde_json::Value> {
    serde_json::from_str(&http(addr, "GET", "/v1/status", "").ok()?).ok()
}

/// Starts `dj serve --mock` and returns it with its address.
fn serve(
    dir: Option<&Path>,
    db: &Path,
    state: &Path,
    models: &Path,
) -> anyhow::Result<(Child, String)> {
    serve_with(dir, db, state, models, &[])
}

/// As [`serve`], with more arguments.
fn serve_with(
    dir: Option<&Path>,
    db: &Path,
    state: &Path,
    models: &Path,
    extra: &[&str],
) -> anyhow::Result<(Child, String)> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("serve").args(extra);
    if let Some(d) = dir {
        cmd.arg(d);
    }
    let mut child = cmd
        .env("DJ_API_TOKEN", bench_token()?)
        .args(["--mock", "--listen", "127.0.0.1:0", "--db"])
        .arg(db)
        .arg("--state-dir")
        .arg(state)
        .arg("--models")
        .arg(models)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting dj serve")?;
    let stdout = child.stdout.take().context("no stdout")?;
    let mut lines = std::io::BufReader::new(stdout).lines();
    let addr = loop {
        let line = lines.next().context("serve exited before it listened")??;
        if let Some(rest) = line.strip_prefix("API on http://") {
            break rest.trim_end_matches("/v1/").to_owned();
        }
    };
    std::thread::spawn(move || lines.for_each(drop));
    Ok((child, addr))
}

/// Seconds from `started` until the status says audio is heard, or `None` after `limit`.
fn first_audio(addr: &str, started: Instant, limit: f64) -> Option<f64> {
    while started.elapsed().as_secs_f64() < limit {
        if let Some(s) = status(addr)
            && !s["playing"].is_null()
            && s["heard_s"].as_f64().unwrap_or(0.0) > 0.0
        {
            return Some(started.elapsed().as_secs_f64());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

fn stop(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn tracks_in(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("mp3" | "m4a" | "flac" | "wav")
            )
        })
        .collect();
    v.sort();
    Ok(v)
}

/// A folder holding copies of `files`.
fn folder(at: &Path, files: &[PathBuf]) -> anyhow::Result<PathBuf> {
    let _ = std::fs::remove_dir_all(at);
    std::fs::create_dir_all(at)?;
    for f in files {
        if let Some(name) = f.file_name() {
            std::fs::copy(f, at.join(name))?;
        }
    }
    Ok(at.to_path_buf())
}

fn long(p: &Path) -> bool {
    let n = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    n.contains("_600s") || n.contains("_900s")
}

fn plain_four_minutes(p: &Path) -> bool {
    let n = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    n.contains("_240s.")
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

fn playback(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let out = args.out.join("playback");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let files: Vec<PathBuf> = tracks_in(&args.set)?
        .into_iter()
        .filter(|p| plain_four_minutes(p))
        .collect();
    // The library is shared with `startup`, which (run first) analyses it cold.
    let music = shared_music(args, &files)?;
    let db = args.out.join("shared.sqlite");

    // Idle, no folder.
    let (child, _) = serve(
        None,
        &out.join("idle.sqlite"),
        &out.join("idle-state"),
        &args.models,
    )?;
    std::thread::sleep(Duration::from_secs(3));
    let idle = rss_mb(child.id()).0;
    stop(child);

    // Analyse first (not measured here), then play.
    let (child, addr) = serve(Some(&music), &db, &out.join("state"), &args.models)?;
    let started = Instant::now();
    let first = first_audio(&addr, started, 1800.0).context("no audio within 30 minutes")?;
    let t0 = Instant::now();
    // Major page faults (pages read back from disk) of the engine's process while it plays
    // (PF-05): how memory pressure becomes an underrun.
    let page_ins = || crate::ffi::process_usage(child.id()).map(|u| u.pageins);
    let page_ins_start = page_ins();
    let mut samples: Vec<(f64, f64)> = Vec::new();
    let mut skips = 0;
    let mut last = serde_json::Value::Null;
    while t0.elapsed().as_secs_f64() < args.seconds {
        let t = t0.elapsed().as_secs_f64();
        samples.push((t, rss_mb(child.id()).0));
        if (skips == 0 && t > 80.0) || (skips == 1 && t > 150.0) {
            skips += 1;
            let body = format!(r#"{{"caller":"bench","request_id":"skip-{skips}","kind":"skip"}}"#);
            http(&addr, "POST", "/v1/commands", &body)?;
        }
        if let Some(s) = status(&addr) {
            last = s;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let page_ins_playing = page_ins();
    // Everything the app runs while a set plays (PF-07): a second folder (the long tracks and
    // the four-minute ones) is chosen, and analysed behind the playing set by one worker.
    let queued: Vec<PathBuf> = tracks_in(&args.set)?
        .into_iter()
        .filter(|p| long(p) || plain_four_minutes(p))
        .collect();
    let queued_dir = folder(&out.join("queued"), &queued)?;
    let body = serde_json::json!({ "folder": queued_dir.canonicalize()?.display().to_string() });
    http(&addr, "POST", "/v1/library/folder", &body.to_string())?;
    let t1 = Instant::now();
    let (mut everything, mut workers_seen) = (0.0f64, 0usize);
    let mut work_seen = Vec::new();
    let mut analysing = true;
    while analysing && t1.elapsed().as_secs_f64() < QUEUED_ANALYSIS_S {
        let (own, kids) = rss_mb(child.id());
        everything = everything.max(own + kids.iter().sum::<f64>());
        workers_seen = workers_seen.max(kids.len());
        let now = status(&addr);
        // Until the folder is analysed (its set then starts), past the first seconds.
        analysing = t1.elapsed().as_secs_f64() < 10.0
            || now
                .as_ref()
                .is_none_or(|s| s["library"]["state"].as_str() == Some("analysing"));
        if let Some(s) = now
            && let Some(w) = s["library"]["work"].as_array()
        {
            for line in w {
                let words = format!(
                    "{} ({})",
                    line["what"].as_str().unwrap_or("?"),
                    line["state"].as_str().unwrap_or("?")
                );
                if !work_seen.contains(&words) {
                    work_seen.push(words);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let page_ins_queued = page_ins();
    stop(child);
    let mut steady: Vec<f64> = samples
        .iter()
        .filter(|s| s.0 >= 30.0)
        .map(|s| s.1)
        .collect();
    let peak = samples.iter().map(|s| s.1).fold(0.0, f64::max);
    let steady = percentile(&mut steady, 0.5);
    let m = &last["metrics"];
    let budget = m["block_budget_us"].as_f64().unwrap_or(0.0);
    let worst = m["render_max_us"].as_f64().unwrap_or(0.0);
    r.parts.insert(
        "playback".into(),
        serde_json::json!({
            "tracks": files.len(),
            "seconds": args.seconds,
            "skips": skips,
            "first_audio_s": first,
            "idle_mb": idle,
            "steady_mb": steady,
            "peak_mb": peak,
            "render_p99_us": m["render_p99_us"],
            "render_max_us": worst,
            "block_budget_us": budget,
            "xruns": m["xruns"],
            "plan_errors": m["plan_errors"],
            "major_page_faults": {
                "while_playing": page_ins_playing.zip(page_ins_start).map(|(b, a)| b.saturating_sub(a)),
                "with_analysis_queued": page_ins_queued.zip(page_ins_playing).map(|(b, a)| b.saturating_sub(a)),
            },
            "realtime_refused": m["realtime_refused"],
            "in_audio_workgroup": m["in_audio_workgroup"],
            "device_buffer_frames": m["device_buffer_frames"],
            "with_analysis_queued": {
                "seconds": t1.elapsed().as_secs_f64(),
                "finished": !analysing,
                "everything_peak_mb": everything,
                "worker_processes": workers_seen,
                "work": work_seen,
            },
        }),
    );
    r.verdict(
        "everything while a set plays (engine, one heavy job)",
        "≤ 2.7 GB",
        format!("{everything:.0} MB ({workers_seen} worker)"),
        Some(everything <= EVERYTHING_PLAYING_MB),
    );
    r.verdict(
        "idle memory",
        "≤ 50 MB",
        format!("{idle:.0} MB"),
        Some(idle <= IDLE_MB),
    );
    r.verdict(
        "playing memory, steady",
        "≤ 400 MB",
        format!("{steady:.0} MB"),
        Some(steady <= PLAYING_STEADY_MB),
    );
    r.verdict(
        "playing memory, peak",
        "≤ 600 MB",
        format!("{peak:.0} MB"),
        Some(peak <= PLAYING_PEAK_MB),
    );
    if budget > 0.0 {
        r.verdict(
            "render block, worst (two decks, no stems)",
            "≤ 25 % of the block",
            format!(
                "{:.0} % ({worst:.0} of {budget:.0} µs)",
                100.0 * worst / budget
            ),
            Some(worst / budget <= RENDER_WORST_SHARE),
        );
    }
    playback_stems(args, &music, &db, r)
}

/// The same set with stems (ST-05): the `folder` separator stores the set's exact stems (made
/// by `scripts/perf-set --stems` into `<set>/stems`) behind a first run, whose peak is the
/// separation job's (ST-04) and reported apart; a second run plays the set with every stem
/// stored, where every transition between two songs with stems hands the vocals over (stem
/// lanes, so stem windows), and is measured as playback is.
fn playback_stems(args: &BenchArgs, music: &Path, db: &Path, r: &mut Report) -> anyhow::Result<()> {
    const WHAT: &str = "playing memory with stems";
    const BUDGET: &str = "≤ 1.2 GB steady, ≤ 1.5 GB peak";
    let stems = args.set.join("stems");
    if !stems.is_dir() {
        r.not_measured(WHAT, BUDGET);
        return Ok(());
    }
    let out = args.out.join("playback-stems");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    // The analysed library, copied: its stem store is made beside it.
    let lib = out.join("lib.sqlite");
    for ext in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{ext}", db.display()));
        if from.is_file() {
            std::fs::copy(&from, format!("{}{ext}", lib.display()))?;
        }
    }
    let config = out.join("stems.toml");
    std::fs::write(
        &config,
        format!(
            "[analysis.stems]\nseparator = \"folder\"\nfolder = {:?}\n",
            stems.canonicalize()?.display().to_string()
        ),
    )?;
    let config_arg = config.display().to_string();
    let (child, addr) = serve_with(
        Some(music),
        &lib,
        &out.join("state"),
        &args.models,
        &["--config", &config_arg],
    )?;
    let started = Instant::now();
    first_audio(&addr, started, 600.0).context("no audio with stems within 10 minutes")?;
    // Until every stem is stored (the set plays meanwhile).
    let mut ingest_peak = 0.0f64;
    let mut ready = (0u64, 0u64);
    while started.elapsed().as_secs_f64() < STEMS_READY_S {
        ingest_peak = ingest_peak.max(rss_mb(child.id()).0);
        if let Some(s) = status(&addr) {
            let st = &s["library"]["stems"];
            ready = (
                st["ready"].as_u64().unwrap_or(0),
                st["total"].as_u64().unwrap_or(0),
            );
            if ready.1 > 0 && ready.0 >= ready.1 {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let ingest_s = started.elapsed().as_secs_f64();
    stop(child);
    // Playing, every stem stored.
    let (child, addr) = serve_with(
        Some(music),
        &lib,
        &out.join("state-playing"),
        &args.models,
        &["--config", &config_arg],
    )?;
    first_audio(&addr, Instant::now(), 600.0).context("no audio with stems stored")?;
    let t0 = Instant::now();
    let mut samples: Vec<(f64, f64)> = Vec::new();
    let (mut stem_bytes_max, mut skips) = (0u64, 0);
    let mut last = serde_json::Value::Null;
    while t0.elapsed().as_secs_f64() < args.seconds {
        let t = t0.elapsed().as_secs_f64();
        samples.push((t, rss_mb(child.id()).0));
        if (skips == 0 && t > 80.0) || (skips == 1 && t > 150.0) {
            skips += 1;
            let body =
                format!(r#"{{"caller":"bench","request_id":"stem-skip-{skips}","kind":"skip"}}"#);
            http(&addr, "POST", "/v1/commands", &body)?;
        }
        if let Some(s) = status(&addr) {
            stem_bytes_max = stem_bytes_max.max(s["metrics"]["stem_bytes"].as_u64().unwrap_or(0));
            last = s;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    stop(child);
    let mut steady: Vec<f64> = samples
        .iter()
        .filter(|s| s.0 >= 30.0)
        .map(|s| s.1)
        .collect();
    let peak = samples.iter().map(|s| s.1).fold(0.0, f64::max);
    let steady = percentile(&mut steady, 0.5);
    let m = &last["metrics"];
    r.parts.insert(
        "playback_stems".into(),
        serde_json::json!({
            "stems_ready": ready.0,
            "stems_total": ready.1,
            "stems_stored_after_s": ingest_s,
            "separation_job_peak_mb": ingest_peak,
            "seconds": args.seconds,
            "skips": skips,
            "steady_mb": steady,
            "peak_mb": peak,
            "stem_bytes_max": stem_bytes_max,
            "render_p99_us": m["render_p99_us"],
            "render_max_us": m["render_max_us"],
            "block_budget_us": m["block_budget_us"],
            "xruns": m["xruns"],
            "plan_errors": m["plan_errors"],
        }),
    );
    r.verdict(
        WHAT,
        BUDGET,
        format!(
            "{steady:.0} MB steady, {peak:.0} MB peak (stem windows up to {:.0} MB; {} of {} songs with stems; storing them peaked at {ingest_peak:.0} MB)",
            stem_bytes_max as f64 / 1e6,
            ready.0,
            ready.1
        ),
        Some(
            stem_bytes_max > 0
                && steady <= PLAYING_STEMS_STEADY_MB
                && peak <= PLAYING_STEMS_PEAK_MB,
        ),
    );
    r.verdict(
        "everything while a set plays, storing stems (folder separator)",
        "≤ 2.7 GB",
        format!(
            "{ingest_peak:.0} MB ({} of {} songs stored in {ingest_s:.0} s)",
            ready.0, ready.1
        ),
        Some(ready.1 > 0 && ready.0 >= ready.1 && ingest_peak <= EVERYTHING_PLAYING_MB),
    );
    separating_behind_a_set(args, music, db, r)
}

const SEPARATING_WHAT: &str = "everything while a set plays, separating (htdemucs)";

#[cfg(not(feature = "research-models"))]
fn separating_behind_a_set(
    _args: &BenchArgs,
    _music: &Path,
    _db: &Path,
    r: &mut Report,
) -> anyhow::Result<()> {
    r.not_built(SEPARATING_WHAT, "≤ 2.7 GB");
    Ok(())
}

/// The personal build's separator behind a playing set (ST-04's job, streamed): the engine's
/// process while htdemucs separates the set's songs one after another into a fresh store, for
/// a few songs or a few minutes.
#[cfg(feature = "research-models")]
fn separating_behind_a_set(
    args: &BenchArgs,
    music: &Path,
    db: &Path,
    r: &mut Report,
) -> anyhow::Result<()> {
    /// Songs separated before the pass stops.
    const SEPARATING_SONGS: u64 = 3;
    /// Longest the pass runs, seconds.
    const SEPARATING_S: f64 = 420.0;
    let out = args.out.join("separating");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let lib = out.join("lib.sqlite");
    for ext in ["", "-wal", "-shm"] {
        let from = PathBuf::from(format!("{}{ext}", db.display()));
        if from.is_file() {
            std::fs::copy(&from, format!("{}{ext}", lib.display()))?;
        }
    }
    let config = out.join("htdemucs.toml");
    std::fs::write(
        &config,
        "[analysis.stems]\nseparator = \"htdemucs\"\nallow_research_models = true\n",
    )?;
    let config_arg = config.display().to_string();
    let (child, addr) = serve_with(
        Some(music),
        &lib,
        &out.join("state"),
        &args.models,
        &["--config", &config_arg],
    )?;
    let started = Instant::now();
    first_audio(&addr, started, 600.0).context("no audio while separating within 10 minutes")?;
    let (mut peak, mut ready, mut separator) = (0.0f64, 0u64, String::new());
    let mut last = serde_json::Value::Null;
    while started.elapsed().as_secs_f64() < SEPARATING_S && ready < SEPARATING_SONGS {
        peak = peak.max(rss_mb(child.id()).0);
        if let Some(s) = status(&addr) {
            let st = &s["library"]["stems"];
            ready = st["ready"].as_u64().unwrap_or(0);
            separator = st["separator"].to_string();
            last = s;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let wall = started.elapsed().as_secs_f64();
    stop(child);
    let _ = std::fs::remove_dir_all(out.join("stems"));
    let m = &last["metrics"];
    r.parts.insert(
        "separating_behind_a_set".into(),
        serde_json::json!({
            "separator": separator,
            "songs_separated": ready,
            "seconds": wall,
            "everything_peak_mb": peak,
            "render_max_us": m["render_max_us"],
            "xruns": m["xruns"],
            "plan_errors": m["plan_errors"],
        }),
    );
    r.verdict(
        SEPARATING_WHAT,
        "≤ 2.7 GB",
        format!("{peak:.0} MB ({ready} songs separated in {wall:.0} s)"),
        Some(ready > 0 && peak <= EVERYTHING_PLAYING_MB),
    );
    Ok(())
}

/// Runs `dj analyze` on `dir` into a fresh library; returns (wall seconds, tracks, peak MB
/// of one worker, peak MB of everything).
fn analyze(
    args: &BenchArgs,
    dir: &Path,
    db: &Path,
    workers: Option<usize>,
) -> anyhow::Result<(f64, usize, f64, f64)> {
    let _ = std::fs::remove_file(db);
    let n = tracks_in(dir)?.len();
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("analyze")
        .arg(dir)
        .arg("--db")
        .arg(db)
        .arg("--models")
        .arg(&args.models);
    if let Some(w) = workers {
        cmd.args(["--workers", &w.to_string()]);
    }
    let started = Instant::now();
    let mut child = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("starting dj analyze")?;
    let (mut worker, mut all) = (0.0f64, 0.0f64);
    loop {
        let (own, kids) = rss_mb(child.id());
        worker = kids.iter().copied().fold(worker, f64::max);
        all = all.max(own + kids.iter().sum::<f64>());
        if child.try_wait()?.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok((started.elapsed().as_secs_f64(), n, worker, all))
}

fn analysis(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let out = args.out.join("analysis");
    std::fs::create_dir_all(&out)?;
    let all = tracks_in(&args.set)?;
    let four: Vec<PathBuf> = all
        .iter()
        .filter(|p| plain_four_minutes(p))
        .cloned()
        .collect();
    let longs: Vec<PathBuf> = all.iter().filter(|p| long(p)).cloned().collect();
    let four_dir = folder(&out.join("four"), &four)?;
    let long_dir = folder(&out.join("long"), &longs)?;
    let mut runs = Vec::new();
    let mut worst_worker = 0.0f64;
    let mut best_rate = 0.0f64;
    // One worker on four tracks only: its rate and memory per track are the same, and the
    // whole bench stays under 15 minutes.
    let one_dir = folder(&out.join("one"), &four[..four.len().min(4)])?;
    for w in [Some(1), Some(4), None] {
        let dir = if w == Some(1) { &one_dir } else { &four_dir };
        let (s, n, worker, total) = analyze(args, dir, &out.join("lib.sqlite"), w)?;
        let rate = n as f64 / s * 60.0;
        worst_worker = worst_worker.max(worker);
        best_rate = best_rate.max(rate);
        runs.push(serde_json::json!({
            "workers": w.map_or_else(|| "default".to_owned(), |w| w.to_string()),
            "tracks": n, "wall_s": s, "tracks_per_min": rate,
            "worker_peak_mb": worker, "all_peak_mb": total,
        }));
    }
    let (s, n, worker, total) = analyze(args, &long_dir, &out.join("long.sqlite"), Some(1))?;
    worst_worker = worst_worker.max(worker);
    r.parts.insert(
        "analysis".into(),
        serde_json::json!({
            "four_minute": runs,
            "long": {"tracks": n, "wall_s": s, "worker_peak_mb": worker, "all_peak_mb": total},
        }),
    );
    r.verdict(
        "analysis memory per worker (up to 15 minutes)",
        "≤ 700 MB",
        format!("{worst_worker:.0} MB"),
        Some(worst_worker <= ANALYSIS_WORKER_MB),
    );
    r.verdict(
        "analysis throughput, full model",
        "≥ 8 tracks a minute",
        format!("{best_rate:.1} a minute"),
        Some(best_rate >= ANALYSIS_TRACKS_PER_MIN),
    );
    Ok(())
}

const SEPARATION_WHAT: &str = "separation of a 4-minute song (time, memory)";
fn separation_budget() -> String {
    format!("≤ {SEPARATION_S:.0} s, ≤ {:.1} GB", SEPARATION_MB / 1000.0)
}

#[cfg(not(feature = "research-models"))]
fn separation(_args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    // The sellable build has no splitter that plays audio (ADR 0024).
    r.not_built(SEPARATION_WHAT, &separation_budget());
    Ok(())
}

/// `dj separate` on the set's first 4-minute track, in its own process, measured from outside;
/// the time is the separation alone, as the command reports it.
#[cfg(feature = "research-models")]
fn separation(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let out = args.out.join("separation");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let Some(track) = tracks_in(&args.set)?
        .into_iter()
        .find(|p| plain_four_minutes(p))
    else {
        r.not_measured(SEPARATION_WHAT, &separation_budget());
        return Ok(());
    };
    let config = out.join("research.toml");
    std::fs::write(&config, "[analysis.stems]\nallow_research_models = true\n")?;
    let started = Instant::now();
    let mut child = Command::new(std::env::current_exe()?)
        .arg("separate")
        .arg(&track)
        .arg("--out")
        .arg(out.join("store"))
        .arg("--models")
        .arg(&args.models)
        .arg("--config")
        .arg(&config)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("starting dj separate")?;
    let mut peak = 0.0f64;
    let status = loop {
        let (own, _) = rss_mb(child.id());
        peak = peak.max(own);
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let wall = started.elapsed().as_secs_f64();
    let mut stdout = String::new();
    if let Some(mut s) = child.stdout.take() {
        s.read_to_string(&mut stdout)?;
    }
    anyhow::ensure!(status.success(), "dj separate failed: {stdout}");
    // "... separated in 63.4 s (...)"
    let separated = stdout
        .split("separated in ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(wall);
    r.parts.insert(
        "separation".into(),
        serde_json::json!({
            "track": track.file_name().map(|n| n.to_string_lossy().into_owned()),
            "separation_s": separated, "wall_s": wall, "peak_mb": peak, "output": stdout.trim(),
        }),
    );
    r.verdict(
        SEPARATION_WHAT,
        &separation_budget(),
        format!("{separated:.1} s, {peak:.0} MB"),
        Some(separated <= SEPARATION_S && peak <= SEPARATION_MB),
    );
    Ok(())
}

fn startup(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let out = args.out.join("startup");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    let files: Vec<PathBuf> = tracks_in(&args.set)?
        .into_iter()
        .filter(|p| plain_four_minutes(p))
        .collect();
    let music = shared_music(args, &files)?;
    let db = args.out.join("shared.sqlite");
    let _ = std::fs::remove_file(&db);
    let mut times = Vec::new();
    for (name, state) in [("cold", "state-cold"), ("warm", "state-warm")] {
        let (child, addr) = serve(Some(&music), &db, &out.join(state), &args.models)?;
        let started = Instant::now();
        let t = first_audio(&addr, started, 1800.0);
        stop(child);
        times.push((name, t));
    }
    let cold = times[0].1;
    let warm = times[1].1;
    r.parts.insert(
        "startup".into(),
        serde_json::json!({"tracks": files.len(), "cold_s": cold, "warm_s": warm}),
    );
    let words = |t: Option<f64>| t.map_or_else(|| "no audio".to_owned(), |t| format!("{t:.1} s"));
    r.verdict(
        "cold start to first audio",
        "≤ 30 s",
        format!("{} ({} tracks)", words(cold), files.len()),
        Some(cold.is_some_and(|t| t <= COLD_START_S)),
    );
    r.verdict(
        "warm start to first audio",
        "≤ 2 s at 107 tracks",
        format!("{} ({} tracks)", words(warm), files.len()),
        Some(warm.is_some_and(|t| t <= WARM_START_S)),
    );
    Ok(())
}

/// Seconds each round of four overlapping clips lasts.
const ENGINE_ROUND_S: u64 = 60;

/// One synthetic source: a sum of partials with a slow tremolo, so every stage has signal.
fn engine_source(sr: u32, seconds: u64, base_hz: f64) -> Vec<f32> {
    let n = (seconds * u64::from(sr)) as usize;
    let f = f64::from(sr);
    (0..n)
        .map(|i| {
            let t = i as f64 / f;
            let mut v = 0.0;
            for k in 1..=4 {
                v += (2.0 * std::f64::consts::PI * base_hz * f64::from(k) * t).sin() / f64::from(k);
            }
            (0.15 * v * (0.75 + 0.25 * (2.0 * std::f64::consts::PI * 0.5 * t).sin())) as f32
        })
        .collect()
}

fn engine_lane(points: &[(u64, f32, CurveShape)]) -> Option<AutomationLane> {
    Some(AutomationLane {
        points: points
            .iter()
            .map(|&(at, value, shape)| LanePoint { at, value, shape })
            .collect(),
    })
}

/// A deck's warp map for one round from output sample `t0`: stretched by `rate` throughout,
/// looping a passage of 0.4 s to 0.7 s (by deck) from the round's 20th second to its 40th
/// (ADR 0025), on to the round's end.
fn engine_anchors(sr: u32, t0: u64, round: u64, rate: f64, deck: usize) -> Vec<WarpAnchor> {
    let s = u64::from(sr);
    let out_of = |frames: f64| (frames / rate).round() as u64;
    let from = 20.0 * f64::from(sr) * rate;
    let len = (0.4 + 0.1 * deck as f64) * f64::from(sr);
    let mut out = t0 + out_of(from);
    let mut anchors = vec![WarpAnchor::new(t0, 0.0), WarpAnchor::new(out, from)];
    while out + out_of(len) < t0 + 40 * s {
        out += out_of(len);
        anchors.push(WarpAnchor::jump(out, from + len, from));
    }
    out += out_of(len);
    anchors.push(WarpAnchor::new(out, from + len));
    // A clip ends before the next on its deck starts.
    let end = t0 + round - 1;
    anchors.push(WarpAnchor::new(end, from + len + (end - out) as f64 * rate));
    anchors
}

/// Four decks for `rounds` rounds of `ENGINE_ROUND_S`: every deck plays a
/// stretched clip with four stems under stem automation, EQ, both filters sweeping, echo and a
/// pitch shift, all at once, and loops a passage in the middle of each round. Every deck sends
/// to the reverb, holds its echo for five seconds and ends on a varispeed tail (a brake on
/// two decks, a spin-back on the others); the riser sweeps over each round's last 20 seconds
/// (ADR 0025). Each round's clips start where the last round's ended.
fn engine_timeline(sr: u32, ids: &[TrackId], rounds: u64) -> Timeline {
    let s = u64::from(sr);
    let f = f64::from(sr);
    let round = ENGINE_ROUND_S * s;
    let mut clips = Vec::new();
    let (mut riser_level, mut riser_hz) = (Vec::new(), Vec::new());
    for r in 0..rounds {
        let t0 = r * round;
        riser_level.extend([
            LanePoint {
                at: t0 + 40 * s,
                value: 0.0,
                shape: CurveShape::Linear,
            },
            LanePoint {
                at: t0 + 59 * s,
                value: 0.05,
                shape: CurveShape::Hold,
            },
            LanePoint {
                at: t0 + 59 * s + s / 2,
                value: 0.0,
                shape: CurveShape::Hold,
            },
        ]);
        riser_hz.extend([
            LanePoint {
                at: t0 + 40 * s,
                value: 200.0,
                shape: CurveShape::Exponential,
            },
            LanePoint {
                at: t0 + 59 * s,
                value: 8_000.0,
                shape: CurveShape::Hold,
            },
        ]);
        let end = t0 + round - 1;
        for (deck, id) in ids.iter().enumerate() {
            let rate = 0.96 + 0.025 * deck as f64;
            let stem = |v: f32| {
                engine_lane(&[
                    (t0, v, CurveShape::Linear),
                    (t0 + round - 1, 1.0 - v, CurveShape::Hold),
                ])
            };
            clips.push(Clip {
                deck: deck as u8,
                media: MediaRef {
                    track_id: *id,
                    path: None,
                },
                trim_db: -6.0,
                warp: WarpMap {
                    anchors: engine_anchors(sr, t0, round, rate, deck),
                },
                lanes: DeckLanes {
                    gain: engine_lane(&[
                        (t0, 0.5, CurveShape::EqualPower),
                        (t0 + round - 1, 0.5, CurveShape::Hold),
                    ]),
                    eq_low: engine_lane(&[
                        (t0, 1.0, CurveShape::Linear),
                        (t0 + round - 1, 0.2, CurveShape::Hold),
                    ]),
                    eq_mid: engine_lane(&[(t0, 0.8, CurveShape::Hold)]),
                    eq_high: engine_lane(&[
                        (t0, 0.6, CurveShape::Linear),
                        (t0 + round - 1, 1.0, CurveShape::Hold),
                    ]),
                    hpf_hz: engine_lane(&[
                        (t0, 20.0, CurveShape::Exponential),
                        (t0 + round - 1, 400.0, CurveShape::Hold),
                    ]),
                    lpf_hz: engine_lane(&[
                        (t0, 20_000.0, CurveShape::Exponential),
                        (t0 + round - 1, 2_000.0, CurveShape::Hold),
                    ]),
                    filter_q: engine_lane(&[(t0, 1.2, CurveShape::Hold)]),
                    echo_send: engine_lane(&[(t0, 0.3, CurveShape::Hold)]),
                    echo_feedback: engine_lane(&[(t0, 0.5, CurveShape::Hold)]),
                    echo_delay_samples: engine_lane(&[(t0, (0.375 * f) as f32, CurveShape::Hold)]),
                    pitch_semitones: engine_lane(&[(
                        t0,
                        if deck % 2 == 0 { 0.0 } else { 1.0 },
                        CurveShape::Hold,
                    )]),
                    echo_hold: engine_lane(&[
                        (t0 + 45 * s, 0.0, CurveShape::Hold),
                        (t0 + 46 * s, 1.0, CurveShape::Hold),
                        (t0 + 51 * s, 0.0, CurveShape::Hold),
                    ]),
                    echo_return: engine_lane(&[
                        (t0 + 51 * s, 1.0, CurveShape::Hold),
                        (t0 + 51 * s + s / 100, 0.0, CurveShape::Hold),
                        (t0 + 52 * s, 1.0, CurveShape::Hold),
                    ]),
                    reverb_send: engine_lane(&[
                        (t0, 0.0, CurveShape::Linear),
                        (end, 0.4, CurveShape::Hold),
                    ]),
                    varispeed: if deck % 2 == 0 {
                        engine_lane(&[
                            (end - 2 * s, rate as f32, CurveShape::Linear),
                            (end - s / 2, 0.0, CurveShape::Hold),
                        ])
                    } else {
                        engine_lane(&[
                            (end - 2 * s, rate as f32, CurveShape::Linear),
                            (end - 2 * s + s / 5, -3.0, CurveShape::Hold),
                        ])
                    },
                    stems: Some(StemLanes {
                        drums: stem(1.0),
                        bass: stem(0.8),
                        vocals: stem(0.0),
                        other: stem(0.5),
                    }),
                },
                sources: None,
            });
        }
    }
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr,
        revision: 1,
        start_sample: 0,
        clips,
        master: MasterLanes {
            riser_level: Some(AutomationLane {
                points: riser_level,
            }),
            riser_hz: Some(AutomationLane { points: riser_hz }),
            ..MasterLanes::default()
        },
    }
}

/// Four decks with stems and effects, rendered block by block in real time on a thread with
/// the render thread's real-time policy: the worst block against the block's real-time budget
/// (PF-05). Takes as long as the output it renders.
fn engine(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let cfg = dj_core::config::EngineConfig::default();
    let sr = cfg.sample_rate_hz;
    let rounds = ((args.engine_minutes * 60.0 / ENGINE_ROUND_S as f64).ceil() as u64).max(1);
    // Sources a little longer than a round at the fastest rate.
    let source_s = ENGINE_ROUND_S + 10;
    let mut media = dj_engine::MediaLibrary::new();
    let mut ids = Vec::new();
    for deck in 0..4u8 {
        let id = TrackId(dj_core::ids::Digest::of_bytes(&[b'e', deck]));
        let base = 55.0 * (1.0 + f64::from(deck) * 0.25);
        let stems: Vec<(Stem, Vec<f32>)> = [Stem::Drums, Stem::Bass, Stem::Vocals, Stem::Other]
            .into_iter()
            .zip([1.0, 0.5, 4.0, 2.0])
            .map(|(stem, k)| (stem, engine_source(sr, source_s, base * k)))
            .collect();
        let mut mix = vec![0.0f32; stems[0].1.len()];
        for (_, x) in &stems {
            for (m, v) in mix.iter_mut().zip(x) {
                *m += v;
            }
        }
        media.insert(
            id,
            dj_engine::TrackBuffer {
                left: mix.clone(),
                right: mix,
            },
        );
        let audio = StemAudio {
            sample_rate_hz: sr,
            stems: stems
                .into_iter()
                .map(|(stem, x)| (stem, vec![x.clone(), x]))
                .collect(),
        };
        media.insert_stems(id, dj_engine::StemBuffers::from_audio(&audio, sr)?);
        ids.push(id);
    }
    let ring = engine_ring(&cfg, engine_timeline(sr, &ids, rounds), &media, args)?;
    let mut engine = dj_engine::Engine::new(&cfg);
    engine.install(engine_timeline(sr, &ids, rounds), &media)?;
    let block = engine.block_frames();
    let blocks = (rounds * ENGINE_ROUND_S * u64::from(sr)) as usize / block;
    let period = Duration::from_secs_f64(block as f64 / f64::from(sr));
    let budget = block as f64 / f64::from(sr) * 1e6;
    // The live process fills its ring before the device starts pulling (`Renderer::pump`):
    // those blocks have no deadline (the first runs the render code for the first time and
    // takes several times a warm block). The bench renders the same first ring untimed and
    // times every block after it (ADR 0038, amended in M10).
    let prefill = ((cfg.lookahead_ms / 1e3 * f64::from(sr)) as usize).max(4 * block) / block;
    let blocks = blocks.saturating_sub(prefill);
    // On its own thread, under the render thread's real-time policy and paced as it is: each
    // block is rendered when its time comes (the live renderer keeps a ring full instead; the
    // work per block is the same).
    let thread = std::thread::Builder::new()
        .name("dj-bench-render".into())
        .spawn(move || {
            let realtime = crate::ffi::realtime::enter_time_constraint(
                period,
                period.mul_f64(crate::play::REALTIME_COMPUTATION),
                period,
            );
            let (mut left, mut right) = (vec![0.0f32; block], vec![0.0f32; block]);
            let mut us = Vec::with_capacity(blocks);
            // Blocks over the share, with where their time went (room reserved up front, so
            // recording one does not allocate between blocks).
            let mut slow: Vec<SlowBlock> = Vec::with_capacity(blocks / 8);
            for _ in 0..prefill {
                engine.render_block(&mut left, &mut right);
            }
            let started = Instant::now();
            for i in 0..blocks {
                let due = started + period.mul_f64(i as f64);
                if let Some(wait) = due.checked_duration_since(Instant::now()) {
                    std::thread::sleep(wait);
                }
                let t = Instant::now();
                engine.render_block(&mut left, &mut right);
                let took = t.elapsed().as_secs_f64() * 1e6;
                us.push(took);
                if took > budget * RENDER_WORST_SHARE && slow.len() < slow.capacity() {
                    let mut decks = [dj_engine::DeckTiming::default(); 4];
                    for (d, timing) in decks.iter_mut().zip(engine.deck_timings()) {
                        *d = timing;
                    }
                    slow.push(SlowBlock {
                        index: prefill + i,
                        us: took,
                        decks,
                    });
                }
            }
            (us, slow, realtime, started.elapsed().as_secs_f64())
        })
        .context("starting the bench's render thread")?;
    let (mut us, slow, realtime, wall) = thread
        .join()
        .map_err(|_| anyhow::anyhow!("the bench's render thread panicked"))?;
    us.sort_by(f64::total_cmp);
    let at = |q: f64| us[((us.len() - 1) as f64 * q) as usize];
    let worst = us.last().copied().unwrap_or(0.0);
    let over = us
        .iter()
        .filter(|&&u| u > budget * RENDER_WORST_SHARE)
        .count();
    r.parts.insert(
        "engine".into(),
        serde_json::json!({
            "decks": 4,
            "stems": 4,
            "effects": [
                "eq", "hpf", "lpf", "echo", "echo hold", "pitch", "stem lanes", "stretch",
                "loops", "reverb", "varispeed", "riser"
            ],
            "minutes": rounds * ENGINE_ROUND_S / 60,
            "blocks": blocks,
            "block_budget_us": budget,
            "p50_us": at(0.5),
            "p99_us": at(0.99),
            "p999_us": at(0.999),
            "worst_us": worst,
            "blocks_over_25_percent": over,
            "wall_s": wall,
            "paced": true,
            "realtime_policy": realtime,
            "prefill_blocks": prefill,
            "slow_blocks": slow_blocks(&slow, budget),
            "ring": ring,
        }),
    );
    let xruns = ring["xruns"].as_u64().unwrap_or(u64::MAX);
    r.verdict(
        "live ring, four decks: never drained",
        "0 underruns",
        format!(
            "{xruns} underruns; fewest frames left {} of {} over {} min",
            ring["low_frames"], ring["capacity_frames"], ring["minutes"]
        ),
        Some(xruns == 0),
    );
    r.verdict(
        "render block, worst (four decks, stems, effects, loops)",
        "≤ 25 % of the block",
        format!(
            "{:.0} % ({worst:.0} of {budget:.0} µs; p99 {:.0} µs; {over} blocks over)",
            worst / budget * 100.0,
            at(0.99)
        ),
        Some(worst / budget <= RENDER_WORST_SHARE),
    );
    Ok(())
}

/// The bench's four decks through the live renderer and its ring (ADR 0015), on a thread
/// under the render thread's real-time policy, drained by a silent device in 512-frame
/// callbacks in real time for `--engine-ring-minutes`: the fewest frames the ring held when
/// the device asked for more, and the underruns. A slow block costs the ring its time; audio
/// stops only if the ring drains.
fn engine_ring(
    cfg: &dj_core::config::EngineConfig,
    timeline: Timeline,
    media: &dj_engine::MediaLibrary,
    args: &BenchArgs,
) -> anyhow::Result<serde_json::Value> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let sr = cfg.sample_rate_hz;
    let (mut ctl, mut renderer, source) = dj_engine::live(cfg);
    ctl.send(dj_engine::prepare(cfg, timeline, media)?)
        .map_err(|_| anyhow::anyhow!("timeline queue full"))?;
    renderer.pump();
    let stop = Arc::new(AtomicBool::new(false));
    let render_stop = Arc::clone(&stop);
    let block = Duration::from_secs_f64(f64::from(cfg.block_frames) / f64::from(sr));
    let render = std::thread::Builder::new()
        .name("dj-bench-ring".into())
        .spawn(move || {
            let realtime = crate::ffi::realtime::enter_time_constraint(
                block,
                block.mul_f64(crate::play::REALTIME_COMPUTATION),
                block,
            );
            renderer.run(&render_stop);
            realtime
        })
        .context("starting the bench's ring render thread")?;
    crate::play::spawn_mock(Box::new(source), sr, Arc::clone(&stop));
    let started = Instant::now();
    let length = Duration::from_secs_f64(args.engine_ring_minutes * 60.0);
    let mut low = u64::MAX;
    while started.elapsed() < length {
        std::thread::sleep(Duration::from_millis(250));
        ctl.collect();
        let st = ctl.status();
        // The low-water mark is published once a second; the first second has none yet.
        if st.played > 2 * u64::from(sr) {
            low = low.min(st.ring_low_frames);
        }
    }
    let st = ctl.status();
    stop.store(true, Ordering::Release);
    let realtime = render
        .join()
        .map_err(|_| anyhow::anyhow!("the bench's ring render thread panicked"))?;
    Ok(serde_json::json!({
        "minutes": args.engine_ring_minutes,
        "capacity_frames": st.ring_capacity_frames,
        "device_buffer_frames": crate::play::MOCK_BUFFER_FRAMES,
        "low_frames": if low == u64::MAX { None } else { Some(low) },
        "xruns": st.xruns,
        "render_max_us": st.render_max_us,
        "render_p99_us": st.render_p99_us,
        "realtime_policy": realtime,
    }))
}

/// A block of the engine bench over the share, and where its time went.
struct SlowBlock {
    index: usize,
    us: f64,
    decks: [dj_engine::DeckTiming; 4],
}

/// What the blocks over the share contain: how many had a stretcher engaging, how many were
/// mostly one stretcher's step, and the ten slowest in detail (µs per deck and stage; `rest`
/// is everything outside the decks: reverb, riser, master, limiter).
fn slow_blocks(slow: &[SlowBlock], budget: f64) -> serde_json::Value {
    let us = |ns: u32| f64::from(ns) / 1e3;
    let engaging = slow
        .iter()
        .filter(|b| b.decks.iter().any(|d| d.engage_ns > 0))
        .count();
    let one_step = slow
        .iter()
        .filter(|b| b.decks.iter().map(|d| us(d.stretch_ns)).fold(0.0, f64::max) > 0.5 * b.us)
        .count();
    let stretch_share = if slow.is_empty() {
        0.0
    } else {
        slow.iter()
            .map(|b| {
                b.decks
                    .iter()
                    .map(|d| us(d.stretch_ns + d.engage_ns))
                    .sum::<f64>()
                    / b.us
            })
            .sum::<f64>()
            / slow.len() as f64
    };
    let mut worst: Vec<&SlowBlock> = slow.iter().collect();
    worst.sort_by(|a, b| b.us.total_cmp(&a.us));
    let detail: Vec<serde_json::Value> = worst
        .iter()
        .take(10)
        .map(|b| {
            let decks_us: f64 = b.decks.iter().map(|d| us(d.total_ns)).sum();
            serde_json::json!({
                "block": b.index,
                "us": b.us,
                "share": b.us / budget,
                "decks": b.decks.iter().map(|d| serde_json::json!({
                    "total_us": us(d.total_ns),
                    "stretch_us": us(d.stretch_ns),
                    "engage_us": us(d.engage_ns),
                })).collect::<Vec<_>>(),
                "rest_us": (b.us - decks_us).max(0.0),
            })
        })
        .collect();
    serde_json::json!({
        "count": slow.len(),
        "with_an_engagement": engaging,
        "mostly_one_stretcher_step": one_step,
        "stretcher_share_mean": stretch_share,
        "slowest": detail,
    })
}

/// Library sizes the scale part measures; the first is the reference the others add to.
const SCALE_SIZES: [usize; 3] = [12, 5_000, 20_000];
/// Start-up to first audio, warm: at 5,000 tracks and at 20,000, seconds.
pub(crate) const SCALE_START_S: [f64; 2] = [5.0, 10.0];
/// Memory over the reference library: at 5,000 tracks and at 20,000, MB.
pub(crate) const SCALE_EXTRA_MB: [f64; 2] = [150.0, 400.0];

/// A library of `n` tracks without `n` songs: one real track from the set, analysed the
/// normal way, and `n - 1` short distinct WAV files, each given a copy of its analysis (and of
/// Apple's activity analysis, where the real track has one, ST-06), stored straight into the
/// library under this build's cache key. What start-up reads, plans and lists is what `n`
/// analysed songs would give, warm; the set starts on the real one.
fn scale_library(
    out: &Path,
    real: &Path,
    n: usize,
    models: &Path,
) -> anyhow::Result<(PathBuf, PathBuf)> {
    let dir = out.join(format!("music-{n}"));
    let db = out.join(format!("lib-{n}.sqlite"));
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(
        real,
        dir.join(real.file_name().context("a set file has a name")?),
    )?;
    let status = Command::new(std::env::current_exe()?)
        .arg("analyze")
        .arg(&dir)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(models)
        .stdout(Stdio::null())
        .status()?;
    anyhow::ensure!(status.success(), "analysing the scale set's real track");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    for i in 1..n {
        let mut w = hound::WavWriter::create(dir.join(format!("t{i:05}.wav")), spec)?;
        // Distinct content, so a distinct track: the index in the first two samples.
        w.write_sample((i % 30_000) as i16)?;
        w.write_sample((i / 30_000) as i16)?;
        for k in 0..798usize {
            w.write_sample((k % 2_000) as i16)?;
        }
        w.finalize()?;
    }
    let config = crate::analyze::load_config(None)?;
    let decoder = dj_analysis::decode::file_decoder().clone();
    let analyzer = dj_analysis::Analyzer::new(config.analysis.clone(), Some(models));
    let key = crate::analyze::cache_key(&analyzer, &decoder)?;
    let mut lib = dj_library::Library::open(&db)?;
    let template = lib
        .tracks()?
        .into_iter()
        .find_map(|r| match r.outcome {
            Some(dj_core::analysis::AnalysisOutcome::Complete(a)) => Some(a),
            _ => None,
        })
        .context("the real track did not analyse")?;
    let system = lib.system_activity(template.track_id, dj_core::stems::SYSTEM_ACTIVITY_SOURCE)?;
    lib.scan(&dir, &|p: &Path| p.extension().is_some_and(|e| e == "wav"))?;
    lib.enqueue_stale(&key, &dir)?;
    while let Some(job) = lib.claim_job(1)? {
        let mut a = template.clone();
        a.track_id = job.track_id;
        lib.complete_job(&job, &dj_core::analysis::AnalysisOutcome::Complete(a))?;
        // Warm as an analysed library is: Apple's answer is stored with the analysis, so
        // start-up does not ask for it again.
        if let Some(frames) = &system {
            lib.store_system_activity(job.track_id, frames)?;
        }
    }
    Ok((dir, db))
}

/// Start-up with large libraries (PF-06): warm start to first audio and memory at 5,000 and
/// 20,000 tracks, against a library of 12.
fn scale(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    let out = args.out.join("scale");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out)?;
    // The DSP tracker (no model): the library's size is measured, not the model.
    let models = out.join("no-models");
    std::fs::create_dir_all(&models)?;
    let real = tracks_in(&args.set)?
        .into_iter()
        .find(|p| plain_four_minutes(p))
        .context("the set has no four-minute track")?;
    let first = real
        .file_stem()
        .and_then(|s| s.to_str())
        .context("a set file has a name")?
        .to_owned();
    let mut runs = Vec::new();
    let mut reference_mb = 0.0;
    for (i, n) in SCALE_SIZES.into_iter().enumerate() {
        let built = Instant::now();
        let (dir, db) = scale_library(&out, &real, n, &models)?;
        let built_s = built.elapsed().as_secs_f64();
        let started = Instant::now();
        let (child, addr) = serve_with(
            Some(&dir),
            &db,
            &out.join(format!("state-{n}")),
            &models,
            &["--first", &first],
        )?;
        let start_s = first_audio(&addr, started, 600.0);
        // Memory once playing has settled.
        std::thread::sleep(Duration::from_secs(5));
        let mb = rss_mb(child.id()).0;
        stop(child);
        if i == 0 {
            reference_mb = mb;
        }
        let extra = mb - reference_mb;
        runs.push(serde_json::json!({
            "tracks": n,
            "library_built_s": built_s,
            "start_to_first_audio_s": start_s,
            "rss_mb": mb,
            "over_reference_mb": extra,
        }));
        if i > 0 {
            let (limit_s, limit_mb) = (SCALE_START_S[i - 1], SCALE_EXTRA_MB[i - 1]);
            r.verdict(
                &format!("warm start at {n} tracks"),
                &format!("≤ {limit_s} s"),
                start_s.map_or_else(|| "no audio".to_owned(), |t| format!("{t:.1} s")),
                Some(start_s.is_some_and(|t| t <= limit_s)),
            );
            r.verdict(
                &format!("memory at {n} tracks, over 12"),
                &format!("+ ≤ {limit_mb} MB"),
                format!("+ {extra:.0} MB ({mb:.0} MB)"),
                Some(extra <= limit_mb),
            );
        }
    }
    r.parts
        .insert("scale".into(), serde_json::json!({ "runs": runs }));
    r.not_measured("replan on the control thread", "≤ 100 ms p99");
    Ok(())
}

#[allow(clippy::print_stdout)] // the table is the command's output
pub(crate) fn run(args: BenchArgs) -> anyhow::Result<ExitCode> {
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    let mut r = Report {
        load_before: load(),
        ..Report::default()
    };
    let all = args.what == Part::All;
    if all || args.what == Part::Engine {
        engine(&args, &mut r)?;
    }
    if all || args.what == Part::Startup {
        startup(&args, &mut r)?;
    }
    if all || args.what == Part::Playback {
        playback(&args, &mut r)?;
    }
    if all || args.what == Part::Analysis {
        analysis(&args, &mut r)?;
    }
    if all || args.what == Part::Scale {
        scale(&args, &mut r)?;
    }
    if all || args.what == Part::Separation {
        separation(&args, &mut r)?;
    }
    if all || args.what == Part::Audition {
        audition(&args, &mut r)?;
    }
    r.load_after = load();
    let path = args.out.join("bench.json");
    std::fs::write(&path, serde_json::to_string_pretty(&r)?)
        .with_context(|| format!("writing {}", path.display()))?;
    println!(
        "load averages: before {}; after {}",
        r.load_before, r.load_after
    );
    for v in &r.verdicts {
        let mark = match v.met {
            Some(true) => "met",
            Some(false) => "MISSED",
            None => "-",
        };
        println!("{mark:7} {:48} {:24} {}", v.what, v.budget, v.measured);
    }
    println!("bench: {}", path.display());
    let missed = r.verdicts.iter().any(|v| v.met == Some(false));
    Ok(if args.check && missed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

/// Auditions four candidates of each transition of a set through the four-minute tracks (all
/// four rendered: no early stop, no repairs), on this thread, and reports CPU seconds per four
/// (TX-04). Analysis uses the shared library, as `startup` does.
fn audition(args: &BenchArgs, r: &mut Report) -> anyhow::Result<()> {
    use dj_audit::audition::Auditioner;
    use std::sync::Arc;
    let files: Vec<PathBuf> = tracks_in(&args.set)?
        .into_iter()
        .filter(|p| plain_four_minutes(p))
        .collect();
    let music = shared_music(args, &files)?;
    let common = crate::analyze::Common {
        db: Some(args.out.join("shared.sqlite")),
        config: None,
        models: Some(args.models.clone()),
    };
    let config = dj_core::config::Config::default();
    let library = crate::library::tracks(&music, &common, None, &config, false, None)?;
    let mut planner = dj_planner::Planner::new(library.plan.clone(), &config);
    planner.add_mashups(&library.mashups);
    let analyses: std::collections::HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> =
        library
            .plan
            .iter()
            .filter_map(|t| t.analysis.clone().map(|a| (t.id, a)))
            .collect();
    let decoder = dj_analysis::decode::file_decoder().clone();
    let sr = config.engine.sample_rate_hz;
    let paths = library.paths.clone();
    let load = |id: TrackId| -> Result<Arc<dj_engine::TrackBuffer>, dj_engine::EngineError> {
        let path = paths
            .get(&id)
            .ok_or_else(|| dj_engine::EngineError::Load(format!("no file for track {id}")))?;
        dj_engine::TrackBuffer::load(&decoder, path, sr).map(Arc::new)
    };
    // The live process audits with the player's buffers: decoding is not auditioning.
    let mut decoded: std::collections::HashMap<TrackId, Arc<dj_engine::TrackBuffer>> =
        std::collections::HashMap::new();
    for t in &library.plan {
        decoded.insert(t.id, load(t.id)?);
    }
    let mut shared = |id: TrackId| -> Result<Arc<dj_engine::TrackBuffer>, dj_engine::EngineError> {
        decoded
            .get(&id)
            .cloned()
            .ok_or_else(|| dj_engine::EngineError::Load(format!("track {id} is not loaded")))
    };
    let mut plan = planner.begin(None)?;
    let mut state = dj_planner::SetState {
        history: vec![plan.first],
        current_pitch: 0,
        current_free_from_s: plan.first_start_s,
        set_length: planner.len(),
        recent: Vec::new(),
        seed: dj_planner::seed_of(plan.first),
    };
    let mut per_four = Vec::new();
    while state.history.len() < planner.len() {
        let Some(step) = planner.next(&state) else {
            break;
        };
        let candidates = planner.audition_candidates(&state, &step, 4)?;
        // A new auditioner each transition, as live: each song's body is measured again.
        let mut auditioner = Auditioner::new(&config, &analyses, &library.vocal_lines);
        let before = crate::ffi::thread_cpu_s().unwrap_or(0.0);
        let mut renders = 0;
        for c in &candidates {
            renders += usize::from(
                auditioner
                    .render(&planner, &plan, c, &mut shared)?
                    .is_some(),
            );
        }
        let cpu = crate::ffi::thread_cpu_s().unwrap_or(0.0) - before;
        if renders > 0 {
            per_four.push(cpu * 4.0 / renders as f64);
        }
        state.history.push(step.track);
        state.current_pitch = step.transition.pitch_shift_semitones;
        state.current_free_from_s = step.free_from_s;
        dj_planner::remember(&mut state.recent, &step.transition, &config.planner.variety);
        plan.steps.push(step);
    }
    let n = per_four.len();
    let median = percentile(&mut per_four.clone(), 0.5);
    let worst = per_four.iter().copied().fold(0.0f64, f64::max);
    r.parts.insert(
        "audition".into(),
        serde_json::json!({"transitions": n, "cpu_s_per_four_median": median,
            "cpu_s_per_four_worst": worst}),
    );
    r.verdict(
        "audition: four candidates of a transition",
        "≤ 6 CPU-s",
        format!("{median:.2} CPU-s median, {worst:.2} worst ({n} transitions)"),
        Some(n > 0 && worst <= AUDITION_FOUR_CPU_S),
    );
    Ok(())
}

/// The four-minute tracks in one folder under `--out`, shared by `startup` and `playback` (one
/// analysis serves both).
fn shared_music(args: &BenchArgs, files: &[PathBuf]) -> anyhow::Result<PathBuf> {
    let at = args.out.join("music");
    if tracks_in(&at).is_ok_and(|t| t.len() == files.len()) {
        return Ok(at);
    }
    folder(&at, files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_set_splits_into_four_minute_and_long_tracks() {
        let p = |s: &str| PathBuf::from(s);
        assert!(plain_four_minutes(&p("x/house_124_am_240s.mp3")));
        assert!(!plain_four_minutes(&p("x/edm_drop_128_240s_stop.mp3")));
        assert!(!plain_four_minutes(&p("x/house_124_am_600s.flac")));
        assert!(long(&p("x/house_124_am_600s.flac")) && long(&p("x/edm_drop_128_900s.flac")));
        let mut v = vec![3.0, 1.0, 2.0];
        assert_eq!(percentile(&mut v, 0.5), 2.0);
        assert_eq!(percentile(&mut [], 0.5), 0.0);
    }

    #[test]
    fn the_engine_bench_loops_on_every_deck_and_is_a_valid_timeline() {
        let ids: Vec<TrackId> = (0..4u8)
            .map(|d| TrackId(dj_core::ids::Digest::of_bytes(&[b'e', d])))
            .collect();
        let t = engine_timeline(48_000, &ids, 2);
        t.validate(&dj_core::timeline::TimelineLimits::default())
            .unwrap_or_else(|e| panic!("{e}"));
        for c in &t.clips {
            let jumps = c.warp.jumps().count();
            assert!((25..=50).contains(&jumps), "{jumps}");
        }
    }
}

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
use serde::Serialize;

/// Idle memory, no folder, MB.
pub(crate) const IDLE_MB: f64 = 50.0;
/// Playing 4-minute tracks without stems: steady memory, MB.
pub(crate) const PLAYING_STEADY_MB: f64 = 400.0;
/// Playing 4-minute tracks without stems: peak memory, MB.
pub(crate) const PLAYING_PEAK_MB: f64 = 600.0;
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

fn http(addr: &str, method: &str, path: &str, body: &str) -> anyhow::Result<String> {
    let mut s = std::net::TcpStream::connect(addr)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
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
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.arg("serve");
    if let Some(d) = dir {
        cmd.arg(d);
    }
    let mut child = cmd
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
            "major_page_faults": "not measured (macOS ps has no per-process count)",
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
    r.not_built(
        "playing memory with stems",
        "≤ 1.2 GB steady, ≤ 1.5 GB peak",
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

fn engine(r: &mut Report) {
    r.parts.insert(
        "engine".into(),
        serde_json::json!({"two_decks_no_stems": "see playback.render_max_us"}),
    );
    r.not_built(
        "render block with stems, four decks and effects",
        "worst ≤ 25 % over 30 minutes",
    );
}

fn scale(r: &mut Report) {
    r.not_measured(
        "start-up memory at 5,000 / 20,000 tracks",
        "+ ≤ 150 MB / + ≤ 400 MB",
    );
    r.not_measured("warm start at 5,000 tracks", "≤ 5 s");
    r.not_measured("replan on the control thread", "≤ 100 ms p99");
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
        engine(&mut r);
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
        scale(&mut r);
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
}

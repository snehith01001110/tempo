//! `dj soak` and `dj play --mock` end to end on a small fixture library.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dj_fixtures::{WavFormat, catalog, render, write_fixture};

fn library(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let specs = catalog();
    for name in [
        "house_124_am",
        "house_48k_124",
        "drift_linear_122_126",
        "hiphop_85",
    ] {
        let spec = specs.iter().find(|s| s.name == name).unwrap();
        let path = write_fixture(dir, &render(spec), WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
    }
}

#[test]
fn soak_runs_clean_on_a_small_library() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("soak")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--hours", "0.15", "--max-gap", "20"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("PASS"));
}

/// TX-12: skips at random moments (a third of the soak's commands) keep every invariant, and
/// the set the soak played, rendered and measured afterwards, passes the scorecard's gates at
/// every pressed skip; a "sooner" one fails at most the phrase gate.
#[test]
fn soak_with_skips_passes_the_gates() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let audit = tmp.path().join("audit");
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("soak")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--hours", "0.15", "--max-gap", "20"])
        .arg("--audit")
        .arg(&audit)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("PASS"));
    assert!(audit.join("report.html").exists());
    // "skips: 9 of 10 transitions meet every gate (pressed 6 of 6, sooner 3 of 4, ...".
    let line = stdout
        .lines()
        .find(|l| l.starts_with("skips: "))
        .expect("the skips' line");
    let pressed: Vec<usize> = line
        .split("pressed ")
        .nth(1)
        .unwrap()
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter_map(|w| w.parse().ok())
        .take(2)
        .collect();
    assert!(pressed[1] >= 3, "too few skips to judge: {line}");
    assert_eq!(pressed[0], pressed[1], "{line}");
    // "Sooner" leaves within two bars: on a downbeat, not always on a phrase (ADR 0026). It
    // fails nothing else.
    for l in stdout.lines().filter(|l| l.starts_with("  Sooner ")) {
        let failures = l.split("): ").nth(1).unwrap();
        assert_eq!(failures, "exit or entry off the phrase", "{l}");
    }
    assert!(
        !stdout
            .lines()
            .any(|l| l.starts_with("  Skip ") || l.starts_with("  DeadAir ")),
        "{stdout}"
    );
}

/// PF-03: a set that starts on two tracks while the others arrive, then loses tracks and gets
/// them back, as a folder that changes while it plays.
#[test]
fn soak_runs_clean_while_the_pool_grows_and_shrinks() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let config = tmp.path().join("dj.toml");
    std::fs::write(&config, "[library]\nstart_after_tracks = 2\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("soak")
        .arg(&music)
        .arg("--config")
        .arg(&config)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--hours", "0.3", "--max-gap", "20", "--arrivals"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(out.status.success(), "{stdout}");
    assert!(!stdout.contains(" 0 pool changes"), "{stdout}");
    assert!(stdout.contains("PASS"));
}

/// GW-05: real files have short gaps of digital silence mid-song (an edit, a break before a
/// drop). A set through songs with a 0.3 s stop in their middle has no plan error and no dead
/// air.
#[test]
fn soak_runs_clean_through_songs_with_a_stop() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    for name in ["house_124_am", "house_48k_124", "edm_drop_128"] {
        let mut spec = dj_fixtures::find(name).unwrap();
        let mid = render(&spec).truth.duration_s / 2.0;
        spec.stops.push(dj_fixtures::Stop {
            at_s: mid,
            length_s: 0.3,
        });
        let path = write_fixture(&music, &render(&spec), WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
    }
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("soak")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--hours", "0.15", "--max-gap", "20"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("plan errors 0"), "{stdout}");
    assert!(stdout.contains("PASS"));
}

#[test]
fn play_takes_console_commands() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let mut child = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("play")
        .arg(&music)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--mock", "--seconds", "6", "--first", "house_124"])
        .arg("--state-dir")
        .arg(tmp.path().join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "next drift").unwrap();
        writeln!(stdin, "soon nonexistent").unwrap();
        writeln!(stdin, "skip").unwrap();
        writeln!(stdin, "status").unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("now playing house_124_am"));
    assert!(stdout.contains("ok: queued next"));
    assert!(stdout.contains("? no track matches"));
    assert!(stdout.contains("ok: skipping"));
    assert!(stdout.contains("xruns 0, resyncs 0"));
}

/// The API token every `dj serve` here is started with (`DJ_API_TOKEN`), as a script that
/// starts the engine would (RL-05).
const TOKEN: &str = "live-cli-test-token-0123456789";

/// A bare HTTP/1.1 exchange with the token; returns (status code, body). Under load (other
/// builds and tests on the machine) a connection can take seconds to be accepted and an answer
/// seconds to come (GW-06: this test failed with a connect timeout under load and passed
/// alone), so connecting is retried for 30 s and an answer is waited for 30 s. What is checked
/// is the same.
fn http(addr: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    http_as(addr, method, path, body, Some(TOKEN))
}

/// A bare HTTP/1.1 exchange, with `token` or without one.
fn http_as(addr: &str, method: &str, path: &str, body: &str, token: Option<&str>) -> (u16, String) {
    use std::io::Read;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let sock: std::net::SocketAddr = addr.parse().unwrap();
    let mut s = loop {
        match std::net::TcpStream::connect_timeout(&sock, std::time::Duration::from_secs(5)) {
            Ok(s) => break s,
            Err(e) if std::time::Instant::now() < deadline => {
                println!("connecting to {addr}: {e}; trying again");
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
            Err(e) => panic!("connecting to {addr} for 30 s: {e}"),
        }
    };
    s.set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        token.map_or(String::new(), |t| format!("Authorization: Bearer {t}\r\n")),
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code = out[9..12].parse().unwrap();
    (
        code,
        out.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned(),
    )
}

fn status(addr: &str) -> serde_json::Value {
    let (code, body) = http(addr, "GET", "/v1/status", "");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str::<serde_json::Value>(&body).unwrap()
}

/// Waits until the folder is analysed and its set is playing.
fn wait_ready(addr: &str) -> serde_json::Value {
    // Analysis of four tracks takes seconds alone and can take minutes under load.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    loop {
        let s = status(addr);
        match s["library"]["state"].as_str() {
            Some("ready") if !s["playing"].is_null() => return s,
            Some("failed") => panic!("the folder failed: {s}"),
            _ => {}
        }
        assert!(
            std::time::Instant::now() < deadline,
            "not ready in 300 s: {s}"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Starts `dj serve` with `args`; returns the child and its API address once it answers.
fn spawn_serve(args: &[&std::ffi::OsStr], env: &[(&str, &str)]) -> (std::process::Child, String) {
    use std::io::BufRead;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dj"));
    cmd.arg("serve")
        .env("DJ_API_TOKEN", TOKEN)
        .args(args)
        .args(["--listen", "127.0.0.1:0"]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut lines = std::io::BufReader::new(stdout).lines();
    let addr = loop {
        let line = lines.next().expect("serve exited early").unwrap();
        if let Some(rest) = line.strip_prefix("API on http://") {
            break rest.trim_end_matches("/v1/").to_owned();
        }
    };
    std::thread::spawn(move || lines.for_each(drop));
    (child, addr)
}

/// A configuration whose set starts once the test library's four tracks are all analysed, as
/// the tests that list the library or ask for a track by name at once assume (the default
/// starts on two, PF-03); written under `dir`.
fn whole_folder_config(dir: &Path) -> PathBuf {
    let config = dir.join("whole-folder.toml");
    std::fs::write(&config, "[library]\nstart_after_tracks = 4\n").unwrap();
    config
}

#[test]
fn serve_starts_without_music_and_plays_the_folder_a_client_chooses() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let state = tmp.path().join("state");
    let config = whole_folder_config(tmp.path());
    let common: Vec<std::ffi::OsString> = vec![
        "--config".into(),
        config.into(),
        "--db".into(),
        tmp.path().join("lib.sqlite").into(),
        "--models".into(),
        tmp.path().join("no-models").into(),
        "--state-dir".into(),
        state.clone().into(),
        "--mock".into(),
        "--seconds".into(),
        // A bound so a failed test leaves no engine running, not a deadline for the test: under
        // load its steps took longer than 60 s, the engine left, and the next request could
        // not connect (GW-06).
        "900".into(),
    ];
    let args: Vec<&std::ffi::OsStr> = common.iter().map(|s| s.as_os_str()).collect();

    // 1. No folder: the API answers, nothing plays, commands are refused with a reason.
    let (mut child, addr) = spawn_serve(&args, &[]);
    let idle = status(&addr);
    assert_eq!(idle["library"]["state"], "empty", "{idle}");
    assert!(idle["playing"].is_null(), "{idle}");
    let idle_session = idle["session_id"].as_str().unwrap().to_owned();
    let (_, body) = http(
        &addr,
        "POST",
        "/v1/commands",
        r#"{"caller":"t","request_id":"1","kind":"skip"}"#,
    );
    assert!(
        body.contains("\"accepted\":false") && body.contains("no music yet"),
        "{body}"
    );
    let (_, body) = http(&addr, "GET", "/v1/library", "");
    assert!(
        body.contains("\"folder\":null") && body.contains("\"tracks\":[]"),
        "{body}"
    );

    // 2. A folder that does not exist is refused; the real one is analysed, then played.
    let (_, body) = http(
        &addr,
        "POST",
        "/v1/library/folder",
        r#"{"folder":"/no/such/folder"}"#,
    );
    assert!(body.contains("\"accepted\":false"), "{body}");
    let choose = format!(r#"{{"folder":{}}}"#, serde_json::json!(music));
    let (code, body) = http(&addr, "POST", "/v1/library/folder", &choose);
    assert_eq!(code, 200, "{body}");
    assert!(body.contains("\"accepted\":true"), "{body}");
    let playing = wait_ready(&addr);
    assert_ne!(
        playing["session_id"],
        idle_session.as_str(),
        "a new set is a new session"
    );
    let (_, body) = http(&addr, "GET", "/v1/library", "");
    let lib: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(lib["tracks"].as_array().unwrap().len(), 4, "{lib}");
    assert_eq!(lib["session_id"], playing["session_id"]);

    // Stop: silence, the engine keeps answering. Resume: the same track again.
    let track = playing["playing"]["track"]["name"].clone();
    let (_, body) = http(&addr, "POST", "/v1/play", "{}");
    assert!(body.contains("already playing"), "{body}");
    let (_, body) = http(&addr, "POST", "/v1/stop", "");
    assert!(body.contains("\"accepted\":true"), "{body}");
    let stopped = status(&addr);
    assert_eq!(stopped["library"]["state"], "stopped", "{stopped}");
    assert!(stopped["playing"].is_null(), "{stopped}");
    let (_, body) = http(&addr, "POST", "/v1/stop", "");
    assert!(body.contains("nothing is playing"), "{body}");
    let (_, body) = http(&addr, "POST", "/v1/play", r#"{"resume":true}"#);
    assert!(body.contains("\"accepted\":true"), "{body}");
    let resumed = wait_ready(&addr);
    assert_eq!(resumed["playing"]["track"]["name"], track, "{resumed}");
    assert!(
        resumed["playing"]["position_s"].as_f64().unwrap_or(0.0) > 0.5,
        "{resumed}"
    );
    // Start over: a new set, from the start.
    http(&addr, "POST", "/v1/stop", "");
    let (_, body) = http(&addr, "POST", "/v1/play", "");
    assert!(body.contains("\"accepted\":true"), "{body}");
    wait_ready(&addr);
    child.kill().unwrap();
    let _ = child.wait();

    // 3. The next start asks for music again (the owner chooses it every time)...
    let (mut child, addr) = spawn_serve(&args, &[]);
    let fresh = status(&addr);
    assert_eq!(fresh["library"]["state"], "empty", "{fresh}");
    assert!(fresh["playing"].is_null(), "{fresh}");
    child.kill().unwrap();
    let _ = child.wait();
    // ...and only `--resume` goes back to the folder of the saved set.
    let mut resume_args = args.clone();
    resume_args.push(std::ffi::OsStr::new("--resume"));
    let (mut child, addr) = spawn_serve(&resume_args, &[]);
    let again = wait_ready(&addr);
    assert!(
        again["library"]["folder"]
            .as_str()
            .unwrap()
            .ends_with("music"),
        "{again}"
    );
    child.kill().unwrap();
    let _ = child.wait();

    // 4. The picker endpoint, with a stand-in picker: cancelled, then a folder.
    std::fs::remove_file(state.join("folder.txt")).unwrap();
    let (mut child, addr) = spawn_serve(&args, &[("DJ_FOLDER_PICKER", "true")]);
    let (_, body) = http(&addr, "POST", "/v1/library/pick", "");
    assert!(body.contains("\"cancelled\":true"), "{body}");
    child.kill().unwrap();
    let _ = child.wait();
    let picker = format!("printf '%s' '{}'", music.display());
    let (mut child, addr) = spawn_serve(&args, &[("DJ_FOLDER_PICKER", &picker)]);
    let (_, body) = http(&addr, "POST", "/v1/library/pick", "");
    assert!(body.contains("\"accepted\":true"), "{body}");
    wait_ready(&addr);
    child.kill().unwrap();
    let _ = child.wait();
}

#[test]
fn serve_takes_api_commands_saves_the_session_and_resumes() {
    use std::io::BufRead;
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let state = tmp.path().join("state");
    let config = whole_folder_config(tmp.path());
    let common = |cmd: &mut Command| {
        cmd.arg(&music)
            .arg("--config")
            .arg(&config)
            .arg("--db")
            .arg(tmp.path().join("lib.sqlite"))
            .arg("--models")
            .arg(tmp.path().join("no-models"))
            .arg("--state-dir")
            .arg(&state)
            .arg("--mock");
    };
    // Starts `dj serve` with `args`; returns the child and its API address.
    let start = |args: &[&str]| {
        let mut serve = Command::new(env!("CARGO_BIN_EXE_dj"));
        serve.arg("serve").env("DJ_API_TOKEN", TOKEN);
        common(&mut serve);
        let mut child = serve
            .args(args)
            .args(["--listen", "127.0.0.1:0"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut lines = std::io::BufReader::new(stdout).lines();
        let addr = loop {
            let line = lines.next().expect("serve exited early").unwrap();
            if let Some(rest) = line.strip_prefix("API on http://") {
                break rest.trim_end_matches("/v1/").to_owned();
            }
        };
        // Keep draining stdout so the child never blocks on a full pipe.
        std::thread::spawn(move || lines.for_each(drop));
        // The API answers at once; the set starts when the folder is analysed.
        wait_ready(&addr);
        std::thread::sleep(std::time::Duration::from_millis(500));
        (child, addr)
    };
    let status = |addr: &str| status(addr);
    let (mut child, addr) = start(&["--seconds", "8", "--first", "house_124"]);
    let first = status(&addr);
    let session = first["session_id"].as_str().unwrap().to_owned();
    assert!(!session.is_empty(), "{first}");
    let playing = &first["playing"];
    assert!(playing["position_s"].as_f64().is_some(), "{first}");
    assert!(playing["duration_s"].as_f64().unwrap() > 10.0, "{first}");
    let (code, body) = http(&addr, "GET", "/v1/library", "");
    assert_eq!(code, 200, "{body}");
    let lib: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(lib["session_id"], session.as_str());
    let names: Vec<&str> = lib["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 4, "{names:?}");
    assert!(names.contains(&"house_124_am"), "{names:?}");
    let (code, body) = http(
        &addr,
        "POST",
        "/v1/commands",
        r#"{"caller":"booth","request_id":"r-1","idempotency_key":"k-1","kind":"play_next","track":"drift"}"#,
    );
    assert_eq!(code, 200, "{body}");
    assert!(body.contains("\"accepted\":true"), "{body}");
    let (code, body) = http(
        &addr,
        "POST",
        "/v1/commands",
        r#"{"caller":"booth","request_id":"r-2","kind":"play_next","track":"no-such-track"}"#,
    );
    assert_eq!(code, 200);
    assert!(body.contains("\"accepted\":false"), "{body}");
    let (code, body) = http(
        &addr,
        "POST",
        "/v1/commands",
        r#"{"caller":"booth","request_id":"r-3","kind":"skip"}"#,
    );
    assert_eq!(code, 200);
    assert!(body.contains("skipping"), "{body}");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let after = status(&addr);
    assert_eq!(after["playing"]["track"]["name"], "house_124_am", "{after}");
    assert_eq!(after["session_id"], session.as_str());
    let (code, body) = http(&addr, "GET", "/v1/metrics", "");
    assert_eq!(code, 200);
    assert!(body.contains("dj_xruns_total 0"), "{body}");
    assert!(child.wait().unwrap().success());
    let log = std::fs::read_to_string(state.join("commands.jsonl")).unwrap();
    // Auditions settle transitions as commands too (TX-04); they are the engine's own.
    let log: String = log
        .lines()
        .filter(|l| !l.contains(r#""caller":"audition""#))
        .map(|l| format!("{l}\n"))
        .collect();
    // The pool the set started with comes first (PF-03), then the two commands that reached
    // the session (the skip is answered by the engine).
    assert_eq!(log.lines().count(), 3, "{log}");
    assert!(
        log.lines()
            .next()
            .unwrap()
            .contains("\"request_id\":\"library-0\""),
        "{log}"
    );
    assert_eq!(log.matches("\"caller\":\"booth\"").count(), 2, "{log}");
    assert!(state.join("session.json").exists());

    // A restart resumes the saved session.
    let mut resume = Command::new(env!("CARGO_BIN_EXE_dj"));
    resume.arg("play");
    common(&mut resume);
    let out = resume
        .args(["--resume", "--seconds", "3"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("resuming "), "{stdout}");
    assert!(stdout.contains("xruns 0"), "{stdout}");

    // A resumed server is a new session to API clients.
    let (mut child, addr) = start(&["--resume", "--seconds", "3"]);
    let resumed = status(&addr);
    let id = resumed["session_id"].as_str().unwrap();
    assert!(!id.is_empty() && id != session, "{resumed}");
    // A command retried across the restart with its idempotency key gets its first answer
    // and is not applied again (GW-06): the keys come back from the command log.
    let (code, body) = http(
        &addr,
        "POST",
        "/v1/commands",
        r#"{"caller":"booth","request_id":"r-1b","idempotency_key":"k-1","kind":"play_next","track":"drift"}"#,
    );
    assert_eq!(code, 200, "{body}");
    assert!(body.contains("\"request_id\":\"r-1b\""), "{body}");
    assert!(body.contains("\"accepted\":true"), "{body}");
    assert!(child.wait().unwrap().success());
    let log = std::fs::read_to_string(state.join("commands.jsonl")).unwrap();
    assert_eq!(log.matches("\"caller\":\"booth\"").count(), 2, "{log}");
}

#[test]
fn serve_refuses_a_ui_without_index_before_analysing() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let empty = tmp.path().join("not-built");
    std::fs::create_dir_all(&empty).unwrap();
    let db = tmp.path().join("lib.sqlite");
    let started = std::time::Instant::now();
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("serve")
        .arg(&music)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .arg("--state-dir")
        .arg(tmp.path().join("state"))
        .arg("--mock")
        .arg("--ui")
        .arg(&empty)
        .args(["--listen", "127.0.0.1:0"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(stderr.contains("index.html"), "{stderr}");
    assert!(!db.exists(), "analysis started before the UI was checked");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn a_track_whose_file_disappears_is_left_out_and_the_set_goes_on() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    // The folder is never scanned again during the test: a rescan would see the file gone
    // and drop the track from the pool (PF-03) before the set tries to read it, and this test
    // is about the read failing. On a loaded machine the analysis outlasts the default
    // interval, so the first rescan would be due the moment the set starts.
    let config = tmp.path().join("dj.toml");
    std::fs::write(&config, "[library]\nrescan_interval_s = 86400.0\n").unwrap();
    let args: Vec<std::ffi::OsString> = vec![
        music.clone().into(),
        "--config".into(),
        config.into(),
        "--db".into(),
        tmp.path().join("lib.sqlite").into(),
        "--models".into(),
        tmp.path().join("no-models").into(),
        "--state-dir".into(),
        tmp.path().join("state").into(),
        "--mock".into(),
        "--first".into(),
        "house_124".into(),
        "--seconds".into(),
        "30".into(),
    ];
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|s| s.as_os_str()).collect();
    let (mut child, addr) = spawn_serve(&args, &[]);
    let st = wait_ready(&addr);

    // A track neither playing nor planned yet, so not in memory: its file goes away.
    let planned: Vec<String> = std::iter::once(st["playing"]["track"]["name"].clone())
        .chain(
            st["upcoming"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| u["to"]["name"].clone()),
        )
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    let gone = [
        "house_124_am",
        "house_48k_124",
        "drift_linear_122_126",
        "hiphop_85",
    ]
    .into_iter()
    .find(|n| !planned.iter().any(|p| p == n))
    .expect("one of four tracks is not planned yet");
    std::fs::remove_file(music.join(format!("{gone}.wav"))).unwrap();

    // Asking for it makes the set need it now.
    let body = format!(r#"{{"caller":"t","request_id":"1","kind":"play_next","track":"{gone}"}}"#);
    let (code, ack) = http(&addr, "POST", "/v1/commands", &body);
    assert_eq!(code, 200, "{ack}");

    // The engine counts the fault. The planner works in the background, so a loaded machine
    // takes a while to try the track: the test waits on the count, not the clock.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let st = status(&addr);
        if st["metrics"]["plan_errors"].as_u64().unwrap() >= 1 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the missing file never counted as a plan error: {st}"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    // And keeps playing, without that track.
    let before = status(&addr)["now_s"].as_f64().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let after = status(&addr);
    assert!(
        after["now_s"].as_f64().unwrap() > before + 1.0,
        "the set stopped: {after}"
    );
    assert!(
        after["metrics"]["plan_errors"].as_u64().unwrap() >= 1,
        "{after}"
    );
    let names: Vec<&str> = after["upcoming"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["to"]["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&gone), "{names:?}");
    assert!(after["requests"].as_array().unwrap().is_empty(), "{after}");
    child.kill().unwrap();
    let _ = child.wait();
}

/// PF-03: the set starts on the folder's first tracks (path order), the rest join it, and a
/// track dropped into the folder mid-set joins it and can be played.
#[test]
fn a_set_starts_on_the_first_tracks_and_takes_in_a_track_added_mid_set() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let config = tmp.path().join("dj.toml");
    std::fs::write(
        &config,
        "[library]\nstart_after_tracks = 2\nrescan_interval_s = 1.0\n",
    )
    .unwrap();
    let state = tmp.path().join("state");
    let args: Vec<std::ffi::OsString> = vec![
        music.clone().into(),
        "--config".into(),
        config.into(),
        "--db".into(),
        tmp.path().join("lib.sqlite").into(),
        "--models".into(),
        tmp.path().join("no-models").into(),
        "--state-dir".into(),
        state.clone().into(),
        "--mock".into(),
        "--seconds".into(),
        "300".into(),
    ];
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|s| s.as_os_str()).collect();
    let (mut child, addr) = spawn_serve(&args, &[]);
    wait_ready(&addr);
    // The log starts with the pool the set started on: the first two files by path.
    let log = std::fs::read_to_string(state.join("commands.jsonl")).unwrap();
    let first: serde_json::Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(first["command"]["caller"], "library", "{first}");
    assert_eq!(
        first["command"]["kind"]["args"]["added"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "{first}"
    );
    let wait_pool = |n: u64| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
        loop {
            let s = status(&addr);
            if s["library"]["pool"].as_u64() == Some(n) {
                return s;
            }
            assert!(std::time::Instant::now() < deadline, "pool not {n}: {s}");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    };
    // The other two join as their analysis finishes.
    wait_pool(4);

    // A track dropped into the folder joins at the next scan...
    let spec = catalog()
        .into_iter()
        .find(|s| s.name == "edm_drop_128")
        .unwrap();
    let path = write_fixture(&music, &render(&spec), WavFormat::Pcm16).unwrap();
    let _ = std::fs::remove_file(path.with_extension("truth.json"));
    wait_pool(5);
    let (_, body) = http(&addr, "GET", "/v1/library", "");
    assert!(body.contains("edm_drop_128"), "{body}");
    // ...and plays later in the same set.
    let session = status(&addr)["session_id"].clone();
    let ask = r#"{"caller":"t","request_id":"n","kind":"play_next","track":"edm_drop_128"}"#;
    let (_, ack) = http(&addr, "POST", "/v1/commands", ask);
    assert!(ack.contains("\"accepted\":true"), "{ack}");
    // A skip pressed while a transition runs shortens it, and one pressed while the last
    // transition's tail still rings (an echo-out's repeats, after its outgoing song is out and
    // the status shows no transition) is about the song leaving: it is accepted and the new
    // song stays (TX-12). The test presses only once the tail is over, so that each press is
    // about the song then playing (CI pressed within the tail and waited 67 s for nothing).
    let tail_over = |s: &serde_json::Value| {
        s["transition"].is_null()
            && s["last_transition"]["end_s"]
                .as_f64()
                .is_none_or(|end| s["now_s"].as_f64().unwrap() > end + 0.5)
    };
    let acks = std::cell::RefCell::new(Vec::<String>::new());
    let skip = || {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let s = loop {
            let s = status(&addr);
            if tail_over(&s) {
                break s;
            }
            assert!(std::time::Instant::now() < deadline, "never quiet: {s}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let n = acks.borrow().len() + 1;
        let body = format!(r#"{{"caller":"t","request_id":"s{n}","kind":"skip"}}"#);
        let (_, ack) = http(&addr, "POST", "/v1/commands", &body);
        assert!(ack.contains("\"accepted\":true"), "{ack}");
        acks.borrow_mut()
            .push(format!("at {} s: {ack}", s["now_s"]));
        s["playing"]["track"]["name"].clone()
    };
    let skipped_from = skip();
    // On a loaded machine the analysis ends late, and the request can come when the next
    // transition is already committed: the skip then plays that one (TX-12) and the request
    // comes after it. Once that song plays, with the requested one next, the test skips it.
    // A skip leaves within the minimum stay and the longest wait (`planner.requests`), plus
    // the transition: the wait restarts at each press.
    let wait = std::time::Duration::from_secs(150);
    let mut deadline = std::time::Instant::now() + wait;
    loop {
        let s = status(&addr);
        if s["playing"]["track"]["name"] == "edm_drop_128" {
            assert_eq!(s["session_id"], session, "the same set");
            break;
        }
        if acks.borrow().len() == 1
            && s["playing"]["track"]["name"] != skipped_from
            && s["pending_skip"].is_null()
            && s["transition"].is_null()
            && s["upcoming"][0]["to"]["name"] == "edm_drop_128"
        {
            skip();
            deadline = std::time::Instant::now() + wait;
        }
        if std::time::Instant::now() >= deadline {
            let log = std::fs::read_to_string(state.join("commands.jsonl")).unwrap_or_default();
            panic!(
                "never played: {s}\nskips: {:#?}\ncommands:\n{log}",
                acks.borrow()
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    child.kill().unwrap();
    let _ = child.wait();
}

/// Presses Skip twice (sooner) and waits for the transition to start; returns its id.
fn skip_into_a_transition(addr: &str) -> String {
    for k in 0..2 {
        let body = format!(r#"{{"caller":"t","request_id":"s{k}","kind":"skip"}}"#);
        let (code, ack) = http(addr, "POST", "/v1/commands", &body);
        assert_eq!(code, 200, "{ack}");
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let s = status(addr);
        if let Some(id) = s["transition"]["id"].as_str() {
            return id.to_owned();
        }
        assert!(std::time::Instant::now() < deadline, "no transition: {s}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[test]
fn one_transition_measured_alone_matches_the_whole_set_audit() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("audit")
        .arg(&music)
        .arg("--out")
        .arg(tmp.path().join("audit"))
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .args(["--no-clips", "--check-single"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = stdout
        .lines()
        .find(|l| l.starts_with("single-transition check"))
        .unwrap();
    println!("{line}");
    let numbers: Vec<f64> = line
        .split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect();
    assert_eq!(numbers.len(), 3, "{line}");
    assert!(numbers.iter().all(|x| *x <= 0.2), "{line}");
}

#[test]
fn a_transition_is_recorded_and_can_be_rated() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let state = tmp.path().join("state");
    let (mut child, addr) = spawn_serve(
        &[
            music.as_os_str(),
            "--db".as_ref(),
            tmp.path().join("lib.sqlite").as_os_str(),
            "--models".as_ref(),
            tmp.path().join("no-models").as_os_str(),
            "--state-dir".as_ref(),
            state.as_os_str(),
            "--mock".as_ref(),
        ],
        &[],
    );
    wait_ready(&addr);
    let id = skip_into_a_transition(&addr);
    let session = status(&addr)["session_id"].as_str().unwrap().to_owned();
    assert_eq!(id, format!("{session}:1"));
    let rate = |verdict: &str, reasons: &str, extra: &str| {
        let body = format!(
            r#"{{"transition":"{id}","verdict":"{verdict}","reasons":[{reasons}],"request_id":"f"{extra}}}"#
        );
        let (code, ack) = http(&addr, "POST", "/v1/feedback", &body);
        assert_eq!(code, 200, "{ack}");
        serde_json::from_str::<serde_json::Value>(&ack).unwrap()
    };
    let ack = rate("down", r#""off_beat","level_dipped""#, "");
    assert_eq!(ack["accepted"], true, "{ack}");
    let ack = rate("up", r#""smooth""#, "");
    assert_eq!(ack["accepted"], true, "{ack}");
    let ack = rate("up", r#""off_beat""#, "");
    assert_eq!(ack["accepted"], false, "{ack}");
    let ack = rate("up", "", r#","rater":{"kind":"guest"}"#);
    assert_eq!(ack["accepted"], false, "{ack}");
    assert!(ack["message"].as_str().unwrap().contains("guest"), "{ack}");
    let long = format!(r#","note":"{}""#, "x".repeat(281));
    assert_eq!(rate("up", "", &long)["accepted"], false);
    let (_, ack) = http(
        &addr,
        "POST",
        "/v1/feedback",
        r#"{"transition":"nope:9","verdict":"up","request_id":"g"}"#,
    );
    assert!(ack.contains("\"accepted\":false"), "{ack}");
    // The status shows the latest rating, and until when it can change.
    let s = status(&addr);
    let shown = if s["transition"]["id"] == id.as_str() {
        &s["transition"]
    } else {
        &s["last_transition"]
    };
    assert_eq!(shown["id"], id.as_str(), "{s}");
    assert_eq!(shown["rating"]["verdict"], "up", "{s}");
    assert!(shown["rateable_until_s"].as_f64().is_some(), "{s}");
    // Once over (and its tails), the transition is measured in the background (FB-05).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(90);
    let measured = loop {
        let records = std::fs::read_to_string(state.join("transitions.jsonl")).unwrap();
        // The set plays on meanwhile (a loaded machine measures slowly): the next transition
        // may be recorded, and measured, too. This one is found by its id.
        let this = format!("\"id\":\"{id}\"");
        if let Some(line) = records
            .lines()
            .find(|l| l.contains("\"kind\":\"measured\"") && l.contains(&this))
        {
            break serde_json::from_str::<serde_json::Value>(line).unwrap();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "not measured: {records}"
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    };
    assert_eq!(measured["id"], id.as_str());
    assert!(
        measured["scorecard"]["hole_lu"].as_f64().is_some(),
        "{measured}"
    );
    assert!(!measured["mix_momentary"].as_array().unwrap().is_empty());
    assert!(status(&addr)["metrics"]["xruns"] == 0);
    // The counts agree with the set log: every transition played so far (the rated one, and
    // any the set has moved on to since), one rated, up. The set plays on, so the two are
    // read until a log read before the counts and one after agree with them.
    let set_log = || {
        let (code, body) = http(&addr, "GET", "/v1/transitions", "");
        assert_eq!(code, 200, "{body}");
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let (counts, log) = loop {
        let before = set_log();
        let (code, body) = http(&addr, "GET", "/v1/feedback/summary", "");
        assert_eq!(code, 200, "{body}");
        let counts: serde_json::Value = serde_json::from_str(&body).unwrap();
        let after = set_log();
        let played = |log: &serde_json::Value| log["transitions"].as_array().unwrap().len();
        // The set log is republished on the live process's own cadence: the rating and the
        // measurement reach it after the counts may.
        let oldest = after["transitions"].as_array().and_then(|t| t.last());
        let oldest_measured = oldest.is_some_and(|t| t["measured"]["hole_lu"].is_f64());
        let oldest_rated = oldest.is_some_and(|t| t["rating"]["verdict"] == "up");
        if played(&before) == played(&after)
            && counts["set_played"].as_u64() == Some(played(&after) as u64)
            && oldest_measured
            && oldest_rated
        {
            break (counts, after);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the counts never agree with the set log: {counts} {after}"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    };
    assert!(counts["set_played"].as_u64().unwrap() >= 1, "{counts}");
    assert_eq!(counts["all_played"], counts["set_played"], "{counts}");
    assert_eq!(counts["set_rated"], 1, "{counts}");
    assert_eq!(counts["set_up"], 1, "{counts}");
    assert_eq!(counts["all_rated"], 1, "{counts}");
    // The set log lists it, newest first (it is the oldest), with its rating and measurement.
    let entries = log["transitions"].as_array().unwrap();
    let first = entries.last().unwrap();
    assert_eq!(first["id"], id.as_str(), "{log}");
    assert_eq!(first["rating"]["verdict"], "up", "{log}");
    assert!(first["measured"]["hole_lu"].as_f64().is_some(), "{log}");
    assert_eq!(log["session_id"], session.as_str());
    child.kill().unwrap();
    let _ = child.wait();
    let ratings = std::fs::read_to_string(state.join("feedback.jsonl")).unwrap();
    assert_eq!(ratings.lines().count(), 2, "{ratings}");
    assert!(ratings.contains(&format!("\"transition\":\"{id}\"")));
    let records = std::fs::read_to_string(state.join("transitions.jsonl")).unwrap();
    let first: serde_json::Value = serde_json::from_str(records.lines().next().unwrap()).unwrap();
    assert_eq!(first["id"], id.as_str());
    assert_eq!(first["cause"], "sooner");
    assert_eq!(first["timeline"]["clips"].as_array().unwrap().len(), 2);
    let signals = std::fs::read_to_string(state.join("signals.jsonl")).unwrap();
    let kinds: Vec<String> = signals
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["signal"].to_string())
        .collect();
    assert_eq!(kinds[..2], ["\"skip\"", "\"sooner\""], "{signals}");
    assert!(
        signals.contains(&format!("\"causes\":\"{id}\"")),
        "{signals}"
    );
}

#[test]
fn replaying_the_sample_log_with_the_same_planner_keeps_every_case() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let sample =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/feedback-sample");
    let out = Command::new(env!("CARGO_BIN_EXE_dj"))
        .args(["feedback", "replay"])
        .arg(&music)
        .arg("--state-dir")
        .arg(&sample)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .arg("--out")
        .arg(tmp.path().join("replay"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    println!("{stdout}");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("replayed 3 rated transitions (0 skipped)"),
        "{stdout}"
    );
    assert!(stdout.contains("down_unchanged: 2"), "{stdout}");
    assert!(stdout.contains("up_kept: 1"), "{stdout}");
}

/// Writes the four-track live library to `$DJ_WRITE_LIBRARY` (used to record
/// `tests/data/feedback-sample`, whose track ids are these files' hashes).
#[test]
#[ignore = "a tool, not a test"]
fn write_the_live_library() {
    let dir = std::env::var("DJ_WRITE_LIBRARY").expect("set DJ_WRITE_LIBRARY");
    library(Path::new(&dir));
}

fn http_bytes(addr: &str, path: &str) -> (u16, String, Vec<u8>) {
    use std::io::Read;
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: Bearer {TOKEN}\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&out[..split]).into_owned();
    let code = head[9..12].parse().unwrap();
    (code, head, out[split + 4..].to_vec())
}

#[test]
fn a_track_has_its_detail_and_waveform() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    // One song gets a cover beside it… in its own folder, so the others have none.
    let covered = music.join("covered");
    std::fs::create_dir_all(&covered).unwrap();
    std::fs::rename(music.join("hiphop_85.wav"), covered.join("hiphop_85.wav")).unwrap();
    let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
    std::fs::write(covered.join("cover.png"), png).unwrap();
    let (mut child, addr) = spawn_serve(
        &[
            music.as_os_str(),
            "--db".as_ref(),
            tmp.path().join("lib.sqlite").as_os_str(),
            "--models".as_ref(),
            tmp.path().join("no-models").as_os_str(),
            "--state-dir".as_ref(),
            tmp.path().join("state").as_os_str(),
            "--mock".as_ref(),
            "--first".as_ref(),
            "house_124_am".as_ref(),
        ],
        &[],
    );
    let s = wait_ready(&addr);
    let id = s["playing"]["track"]["id"].as_str().unwrap().to_owned();
    // What is heard trails what is rendered by at most the ring (HU-07); the output is metered.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    let s2 = status(&addr);
    let (now, heard) = (
        s2["now_s"].as_f64().unwrap(),
        s2["heard_s"].as_f64().unwrap(),
    );
    let ring_s = s2["metrics"]["ring_capacity_frames"].as_f64().unwrap() / 48_000.0;
    assert!(
        heard <= now && now - heard <= ring_s + 0.15,
        "now {now}, heard {heard}, ring {ring_s}"
    );
    let lufs = s2["metrics"]["output_lufs"].as_f64().unwrap();
    assert!(lufs > -40.0 && lufs < 0.0, "output {lufs} LUFS");
    assert!(
        (s2["playing"]["rate"].as_f64().unwrap() - 1.0).abs() < 0.1,
        "{s2}"
    );
    let (code, body) = http(&addr, "GET", &format!("/v1/tracks/{id}"), "");
    assert_eq!(code, 200, "{body}");
    let d: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(d["track"]["name"], "house_124_am");
    // 124 BPM: beats about 0.484 s apart, bars of four.
    let beats: Vec<f64> = d["beats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_f64().unwrap())
        .collect();
    assert!(beats.len() > 100, "{} beats", beats.len());
    let gap = (beats[60] - beats[20]) / 40.0;
    assert!((gap - 60.0 / 124.0).abs() < 0.005, "beat gap {gap}");
    assert_eq!(d["beats_per_bar"], 4);
    assert!(d["bars"].as_array().unwrap().len() > 25);
    assert!(!d["sections"].as_array().unwrap().is_empty());
    assert!(!d["phrase_starts"].as_array().unwrap().is_empty());
    assert!(d["overview"]["values"].as_array().unwrap().len() > 1000);
    let key = d["waveform"]["key"].as_str().unwrap().to_owned();
    // The playing track was loaded, so its waveform was made.
    let (code, head, bytes) = http_bytes(&addr, &format!("/v1/tracks/{id}/waveform?v={key}"));
    assert_eq!(code, 200, "{head}");
    assert!(head.contains("immutable"), "{head}");
    assert_eq!(&bytes[..4], b"DJWF");
    let points = u32::from_le_bytes(bytes[16..20].try_into().unwrap()) as usize;
    assert_eq!(bytes[20], 3, "three lanes");
    assert_eq!(bytes.len(), 21 + 3 + 3 * points);
    let duration = d["track"]["duration_s"].as_f64().unwrap();
    assert!(
        (points as f64 - duration * 48_000.0 / 256.0).abs() < 2.0,
        "{points}"
    );
    let (code, _) = http(&addr, "GET", &format!("/v1/tracks/{}", "0".repeat(64)), "");
    assert_eq!(code, 404);
    let (code, _, _) = http_bytes(&addr, &format!("/v1/tracks/{id}/art"));
    assert_eq!(code, 404, "no artwork yet");
    let (_, body) = http(&addr, "GET", "/v1/library", "");
    let lib: serde_json::Value = serde_json::from_str(&body).unwrap();
    let hiphop = lib["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "hiphop_85")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (code, head, bytes) = http_bytes(&addr, &format!("/v1/tracks/{hiphop}/art"));
    assert_eq!(code, 200, "{head}");
    assert!(
        head.contains("image/png") && head.contains("nosniff"),
        "{head}"
    );
    assert_eq!(bytes, png);
    child.kill().unwrap();
    let _ = child.wait();
}

/// RL-05: `dj serve` makes a token of its own and prints it once; without it the API refuses;
/// `--no-token` turns the check off.
#[test]
fn serve_makes_a_token_and_the_api_needs_it() {
    use std::io::BufRead;
    let tmp = tempfile::tempdir().unwrap();
    let start = |extra: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dj"))
            .arg("serve")
            .env_remove("DJ_API_TOKEN")
            .arg("--db")
            .arg(tmp.path().join("lib.sqlite"))
            .arg("--models")
            .arg(tmp.path().join("no-models"))
            .arg("--state-dir")
            .arg(tmp.path().join("state"))
            .args(["--mock", "--listen", "127.0.0.1:0"])
            .args(extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut addr = String::new();
        let token = loop {
            let line = lines.next().expect("serve exited early").unwrap();
            if let Some(rest) = line.strip_prefix("API on http://") {
                addr = rest.trim_end_matches("/v1/").to_owned();
            }
            if let Some(t) = line.strip_prefix("API token: ") {
                break t.to_owned();
            }
        };
        std::thread::spawn(move || lines.for_each(drop));
        (child, addr, token)
    };

    let (mut child, addr, token) = start(&[]);
    assert_eq!(token.len(), 64, "{token}");
    let (code, body) = http_as(&addr, "GET", "/v1/status", "", None);
    assert_eq!(code, 401, "{body}");
    assert!(body.contains("needs the API token"), "{body}");
    let (code, _) = http_as(&addr, "POST", "/v1/stop", "", None);
    assert_eq!(code, 401);
    let (code, body) = http_as(&addr, "GET", "/v1/status", "", Some(&token));
    assert_eq!(code, 200, "{body}");
    let (code, _) = http_as(&addr, "GET", "/v1/metrics", "", None);
    assert_eq!(code, 200, "numbers only, no song: open");
    child.kill().unwrap();
    child.wait().unwrap();

    let (mut child, addr, token) = start(&["--no-token"]);
    assert!(token.starts_with("none"), "{token}");
    let (code, _) = http_as(&addr, "GET", "/v1/status", "", None);
    assert_eq!(code, 200);
    child.kill().unwrap();
    child.wait().unwrap();
}

/// RL-06: the app starts the engine in a process group of its own with a pipe on its standard
/// input. When the pipe closes (the app quit or was killed) the engine stops, and so do its
/// analysis workers (ADR 0055): nothing of it is left running.
#[test]
fn serve_quits_with_its_workers_when_stdin_closes() {
    use std::io::BufRead;
    use std::os::unix::process::CommandExt;
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let mut child = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("serve")
        .env("DJ_API_TOKEN", TOKEN)
        .arg("--db")
        .arg(tmp.path().join("lib.sqlite"))
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .arg("--state-dir")
        .arg(tmp.path().join("state"))
        .args(["--mock", "--listen", "127.0.0.1:0", "--workers", "2"])
        .arg("--quit-when-stdin-closes")
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let group = child.id().to_string();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let addr = loop {
        let line = lines.next().expect("serve exited early").unwrap();
        if let Some(rest) = line.strip_prefix("API on http://") {
            break rest.trim_end_matches("/v1/").to_owned();
        }
    };
    std::thread::spawn(move || lines.for_each(drop));
    // The engine's group, and its analysis workers (each in a group of its own, ADR 0055).
    let workers = format!(
        "analyze-worker.* --db {}",
        tmp.path().join("lib.sqlite").display()
    );
    let in_group = || {
        let count = |args: &[&str]| {
            let out = Command::new("pgrep").args(args).output().unwrap();
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter(|l| !l.trim().is_empty())
                .count()
        };
        count(&["-g", &group]) + count(&["-f", &workers])
    };
    // Analysis starts: the engine starts its workers.
    let choose = format!(r#"{{"folder":{}}}"#, serde_json::json!(music));
    let (code, body) = http(&addr, "POST", "/v1/library/folder", &choose);
    assert_eq!(code, 200, "{body}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while in_group() < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "no analysis worker started"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The app goes away: its end of the pipe closes.
    drop(child.stdin.take());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        if child.try_wait().unwrap().is_some() && in_group() == 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} processes of the engine's group still running",
            in_group()
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

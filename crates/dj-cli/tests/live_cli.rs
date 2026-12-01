//! `dj soak` and `dj play --mock` end to end on a small fixture library.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::Write;
use std::path::Path;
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

/// A bare HTTP/1.1 exchange; returns (status code, body).
fn http(addr: &str, method: &str, path: &str, body: &str) -> (u16, String) {
    use std::io::Read;
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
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

#[test]
fn serve_takes_api_commands_saves_the_session_and_resumes() {
    use std::io::BufRead;
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    library(&music);
    let state = tmp.path().join("state");
    let common = |cmd: &mut Command| {
        cmd.arg(&music)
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
        serve.arg("serve");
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
        std::thread::sleep(std::time::Duration::from_millis(500));
        (child, addr)
    };
    let status = |addr: &str| {
        let (code, body) = http(addr, "GET", "/v1/status", "");
        assert_eq!(code, 200, "{body}");
        serde_json::from_str::<serde_json::Value>(&body).unwrap()
    };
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
    assert_eq!(log.lines().count(), 2, "{log}");
    assert!(log.contains("\"booth\""));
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
    assert!(out.status.success());
    assert!(stdout.contains("resuming "), "{stdout}");
    assert!(stdout.contains("xruns 0"), "{stdout}");

    // A resumed server is a new session to API clients.
    let (mut child, addr) = start(&["--resume", "--seconds", "2"]);
    let resumed = status(&addr);
    let id = resumed["session_id"].as_str().unwrap();
    assert!(!id.is_empty() && id != session, "{resumed}");
    assert!(child.wait().unwrap().success());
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

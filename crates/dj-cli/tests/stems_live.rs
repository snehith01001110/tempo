//! ST-04 end to end: `dj serve` separates stems behind a playing set (the `folder` separator
//! stands in for a splitter, with each fixture's exact stems), stores them, tells the session,
//! and the plan uses them from the next replan.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dj_fixtures::{WavFormat, catalog, render, write_fixture, write_stems};

const TRACKS: [&str; 4] = [
    "house_124_am",
    "house_48k_124",
    "drift_linear_122_126",
    "edm_drop_128",
];

/// The API token the engine is started with (RL-05).
const TOKEN: &str = "stems-live-test-token-0123456789";

/// Writes the fixtures into `music` and their exact stems into `stems/<name>/`.
fn library(music: &Path, stems: &Path) {
    std::fs::create_dir_all(music).unwrap();
    let specs = catalog();
    for name in TRACKS {
        let spec = specs.iter().find(|s| s.name == name).unwrap();
        let rendered = render(spec);
        let path = write_fixture(music, &rendered, WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
        write_stems(&stems.join(name), &rendered).unwrap();
    }
}

fn get(addr: &str, path: &str) -> (u16, Vec<u8>) {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: \
         close\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let code = String::from_utf8_lossy(&out[9..12]).parse().unwrap();
    (code, out[split + 4..].to_vec())
}

fn post(addr: &str, path: &str, body: &str) -> String {
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {TOKEN}\r\nConnection: \
         close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

fn json(addr: &str, path: &str) -> serde_json::Value {
    let (code, body) = get(addr, path);
    assert_eq!(code, 200, "{path}: {}", String::from_utf8_lossy(&body));
    serde_json::from_slice(&body).unwrap()
}

/// Polls the status until `done` holds (at most `secs`).
fn wait(addr: &str, secs: u64, done: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let s = json(addr, "/v1/status");
        if done(&s) {
            return s;
        }
        assert!(Instant::now() < deadline, "not in {secs} s: {s}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn stems_separated_behind_a_playing_set_are_stored_announced_and_used() {
    let tmp = tempfile::tempdir().unwrap();
    let music = tmp.path().join("music");
    let exact = tmp.path().join("exact-stems");
    library(&music, &exact);
    let config = tmp.path().join("dj.toml");
    std::fs::write(
        &config,
        format!(
            // The set starts on all four tracks, as the counts below assume (the default
            // starts on two, PF-03). Apple's activity analysis is off (on macOS 27 it would
            // give vocal lines at the start, which the checks below say there are not).
            "[library]\nstart_after_tracks = 4\n\n[analysis.stems]\nseparator = \"folder\"\nfolder = {:?}\nsystem_activity = false\n",
            exact.display().to_string()
        ),
    )
    .unwrap();
    let state = tmp.path().join("state");
    let db = tmp.path().join("lib.sqlite");
    let mut child = Command::new(env!("CARGO_BIN_EXE_dj"))
        .arg("serve")
        .arg(&music)
        .arg("--db")
        .arg(&db)
        .arg("--models")
        .arg(tmp.path().join("no-models"))
        .arg("--config")
        .arg(&config)
        .arg("--state-dir")
        .arg(&state)
        // It runs until the test is done and types `quit`: a fixed length of set (it was 25 s)
        // ran out on a loaded CI machine before the stems were in, and the API went away.
        .args(["--mock", "--first", "house_124_am", "--console"])
        .args(["--listen", "127.0.0.1:0"])
        .env("DJ_API_TOKEN", TOKEN)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    let addr = loop {
        let line = lines.next().expect("serve exited early").unwrap();
        if let Some(rest) = line.strip_prefix("API on http://") {
            break rest.trim_end_matches("/v1/").to_owned();
        }
    };
    std::thread::spawn(move || lines.for_each(drop));

    // The set starts before any stems exist, and they arrive while it plays.
    let first = wait(&addr, 120, |s| {
        s["library"]["state"] == "ready" && !s["playing"].is_null()
    });
    let stems = &first["library"]["stems"];
    assert_eq!(stems["separator"], "folder:1", "{first}");
    assert_eq!(stems["total"], 4, "{first}");
    let done = wait(&addr, 60, |s| s["library"]["stems"]["ready"] == 4);
    let stems = &done["library"]["stems"];
    println!("stems: {stems}");
    assert!(stems["cache_bytes"].as_u64().unwrap() > 0);
    assert!(stems["separating"].is_null());

    // Every track's detail says so and serves its stem waveforms.
    let lib = json(&addr, "/v1/library");
    for t in lib["tracks"].as_array().unwrap() {
        let id = t["id"].as_str().unwrap();
        let d = json(&addr, &format!("/v1/tracks/{id}"));
        assert_eq!(d["stems"], true, "{d}");
        let key = d["stem_waveform"]["key"].as_str().unwrap();
        assert!(key.ends_with(":stems:folder:1"), "{key}");
        let (code, bytes) = get(&addr, &format!("/v1/tracks/{id}/stems/waveform?v={key}"));
        assert_eq!(code, 200);
        assert_eq!(&bytes[..4], b"DJWF");
        assert_eq!(bytes[20], 4, "four stem lanes");
        // What the show draws besides the waveforms (SH-10): the analysis's events, labels
        // and key margin; vocal lines only from what was known when the set started (the
        // stems arrived after it), so none here.
        assert!(d["sections"][0]["label"]["kind"].is_string(), "{d}");
        assert!(d["vocals"].is_null(), "{d}");
        if t["name"] == "edm_drop_128" {
            let events = d["events"].as_array().unwrap();
            assert!(events.iter().any(|e| e["kind"] == "drop"), "{d}");
            assert!(d["key_margin"].as_f64().is_some(), "{d}");
        }
    }

    // The plan uses them: a blend hands the vocals over through stem lanes. The host asks for
    // a blend (the planner picks echo-outs between these fixtures on its own).
    let reply = post(
        &addr,
        "/v1/commands",
        r#"{"caller":"test","request_id":"t-1","kind":"technique","template":"blend_bass_swap"}"#,
    );
    println!("technique: {}", reply.lines().last().unwrap_or_default());
    // Details are rebuilt on the control loop's next pass after the replan.
    let deadline = Instant::now() + Duration::from_secs(10);
    let (template, stem_lanes) = loop {
        let s = json(&addr, "/v1/status");
        let next = s["upcoming"][0]["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let d = json(&addr, &format!("/v1/transitions/{next}"));
        let lanes = d["decks"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|k| k["lanes"].as_array().unwrap().clone())
            .filter(|l| l["param"] == "stem_vocals")
            .count();
        if d["template"] == "blend_bass_swap" || Instant::now() > deadline {
            break (d["template"].clone(), lanes);
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    println!("next transition {template}: {stem_lanes} vocal stem lanes");
    assert_eq!(template, "blend_bass_swap");
    assert_eq!(stem_lanes, 2, "both decks hand the vocals over");
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"quit\n").unwrap();
    stdin.flush().unwrap();
    assert!(child.wait().unwrap().success());

    // The arrival is in the command log, so the set can be replayed.
    let log = std::fs::read_to_string(state.join("commands.jsonl")).unwrap();
    let arrivals: Vec<&str> = log.lines().filter(|l| l.contains("stems_ready")).collect();
    assert!(!arrivals.is_empty(), "{log}");
    assert!(log.contains("\"caller\":\"stems\""), "{log}");

    // Stored by the folder separator's id.
    let store = tmp.path().join("stems").join("v2").join("folder_1");
    let entries = std::fs::read_dir(&store)
        .map(|d| d.count())
        .unwrap_or_else(|e| panic!("{}: {e}", store.display()));
    assert_eq!(entries, 4);
}

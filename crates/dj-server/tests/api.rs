//! The HTTP and WebSocket API against a stand-in control loop.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use dj_core::analysis::MixCapability;
use dj_server::auth::ApiToken;
use dj_server::{
    Ack, ApiKind, ApiOptions, HEARTBEAT, KeyNotation, LibraryTrack, LibraryView, MetricsView,
    PlayingView, StatusView, TrackView, serve,
};

/// A bare HTTP/1.1 exchange; returns (status code, body).
fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code = out[9..12].parse().unwrap();
    let body = out
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or_default()
        .to_owned();
    (code, body)
}

fn options() -> ApiOptions {
    ApiOptions {
        session_id: "s-1".into(),
        library: vec![LibraryTrack {
            id: "ab".into(),
            name: "house".into(),
            title: None,
            artist: None,
            duration_s: 300.0,
            bpm: Some(124.0),
            key: Some("Am".into()),
            key_code: Some("1m".into()),
            key_notation: KeyNotation::OpenKey,
            energy: Some(0.5),
            capability: MixCapability::Full,
        }],
        ui: None,
        ..ApiOptions::default()
    }
}

fn view(revision: u64) -> StatusView {
    StatusView {
        now_s: revision as f64,
        revision,
        playing: Some(PlayingView {
            track: TrackView {
                id: "ab".into(),
                name: "house".into(),
                ..TrackView::default()
            },
            position_s: Some(12.0),
            duration_s: Some(300.0),
            rate: Some(1.0),
        }),
        metrics: MetricsView {
            xruns: 3,
            ..MetricsView::default()
        },
        ..StatusView::default()
    }
}

#[test]
fn commands_status_metrics_and_events() {
    let (server, mut link) = serve("127.0.0.1:0".parse().unwrap(), options()).unwrap();
    let addr = server.addr();
    link.publish(view(1));

    // A stand-in control loop answering commands.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let control = std::thread::spawn(move || {
        let mut seen = Vec::new();
        while !stop2.load(std::sync::atomic::Ordering::Acquire) {
            if let Some(req) = link.try_recv() {
                let ack = Ack {
                    request_id: req.command.request_id.clone(),
                    accepted: true,
                    effective_at_s: Some(12.5),
                    message: format!("{:?}", req.command.kind),
                };
                seen.push(req.command.clone());
                let _ = req.reply.send(ack);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        (seen, link)
    });

    let (code, body) = http(
        addr,
        "POST",
        "/v1/commands",
        &[
            ("Content-Type", "application/json"),
            ("Idempotency-Key", "k-1"),
        ],
        r#"{"caller":"booth","request_id":"r-1","kind":"play_soon","track":"house","within":2}"#,
    );
    assert_eq!(code, 200, "{body}");
    let ack: Ack = serde_json::from_str(&body).unwrap();
    assert_eq!(ack.request_id, "r-1");
    assert!(ack.accepted);
    assert_eq!(ack.effective_at_s, Some(12.5));

    // The style (TX-10): its own route, the same command.
    let (code, body) = http(
        addr,
        "POST",
        "/v1/style",
        &[("Content-Type", "application/json")],
        r#"{"value":0.25}"#,
    );
    assert_eq!(code, 200, "{body}");
    assert!(serde_json::from_str::<Ack>(&body).unwrap().accepted);

    let (code, body) = http(addr, "GET", "/v1/status", &[], "");
    assert_eq!(code, 200);
    let v: StatusView = serde_json::from_str(&body).unwrap();
    assert_eq!(
        v,
        StatusView {
            session_id: "s-1".into(),
            ..view(1)
        },
        "published with this server's session id"
    );

    let (code, body) = http(addr, "GET", "/v1/metrics", &[], "");
    assert_eq!(code, 200);
    assert!(body.contains("dj_xruns_total 3"), "{body}");

    let (code, body) = http(addr, "GET", "/v1/licenses", &[], "");
    assert_eq!(code, 200);
    assert_eq!(body, dj_server::notices::THIRD_PARTY_NOTICES);
    assert!(
        body.contains("symphonia-core"),
        "the notices name the shipped crates"
    );

    let (code, _) = http(
        addr,
        "POST",
        "/v1/commands",
        &[("Content-Type", "application/json")],
        r#"{"nonsense":1}"#,
    );
    assert!(code == 400 || code == 422, "{code}");

    // WebSocket: the current view, then each change.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        use futures_util::StreamExt;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/events"))
            .await
            .unwrap();
        let first = ws.next().await.unwrap().unwrap();
        let v: StatusView = serde_json::from_str(first.to_text().unwrap()).unwrap();
        assert_eq!(v.revision, 1);
        stop.store(true, std::sync::atomic::Ordering::Release);
    });
    let (seen, link) = control.join().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[1].kind,
        ApiKind::Style {
            value: dj_server::StyleValue(0.25)
        }
    );
    assert_eq!(seen[0].caller, "booth");
    assert_eq!(seen[0].idempotency_key.as_deref(), Some("k-1"));
    assert_eq!(
        seen[0].kind,
        ApiKind::PlaySoon {
            track: "house".into(),
            within: Some(2)
        }
    );
    rt.block_on(async {
        use futures_util::StreamExt;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/events"))
            .await
            .unwrap();
        let _ = ws.next().await.unwrap().unwrap();
        link.publish(view(2));
        let next = tokio::time::timeout(Duration::from_secs(2), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let v: StatusView = serde_json::from_str(next.to_text().unwrap()).unwrap();
        assert_eq!(v.revision, 2);
    });

    // Nobody answers: 503 after the reply timeout.
    let started = Instant::now();
    let (code, _) = http(
        addr,
        "POST",
        "/v1/commands",
        &[("Content-Type", "application/json")],
        r#"{"caller":"booth","request_id":"r-2","kind":"skip"}"#,
    );
    assert_eq!(code, 503);
    assert!(started.elapsed() < Duration::from_secs(4));
    drop(link);
    drop(server);
}

#[test]
fn the_first_status_already_carries_the_session_id() {
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), options()).unwrap();
    let (code, body) = http(server.addr(), "GET", "/v1/status", &[], "");
    assert_eq!(code, 200);
    let v: StatusView = serde_json::from_str(&body).unwrap();
    assert_eq!(v.session_id, "s-1");
    assert_eq!(v.playing, None);
}

#[test]
fn a_frozen_status_is_repeated_as_a_heartbeat() {
    let (server, link) = serve("127.0.0.1:0".parse().unwrap(), options()).unwrap();
    let addr = server.addr();
    link.publish(view(7));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        use futures_util::StreamExt;
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/v1/events"))
            .await
            .unwrap();
        let first = ws.next().await.unwrap().unwrap();
        let started = Instant::now();
        // Nothing is published; the same status must arrive again within the heartbeat.
        let again = tokio::time::timeout(Duration::from_millis(1500), ws.next())
            .await
            .expect("a heartbeat within 1.5 s")
            .unwrap()
            .unwrap();
        let waited = started.elapsed();
        assert_eq!(again.to_text().unwrap(), first.to_text().unwrap());
        assert!(
            waited >= HEARTBEAT - Duration::from_millis(100),
            "{waited:?}"
        );
    });
    drop(link);
    drop(server);
}

#[test]
fn the_library_is_listed_from_memory() {
    // No control loop runs: the library must not need one.
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), options()).unwrap();
    let (code, body) = http(server.addr(), "GET", "/v1/library", &[], "");
    assert_eq!(code, 200, "{body}");
    let v: LibraryView = serde_json::from_str(&body).unwrap();
    assert_eq!(v.session_id, "s-1");
    assert_eq!(v.tracks, options().library);
    assert!(body.contains("\"capability\":\"full\""), "{body}");
    assert!(
        body.contains("\"key_code\":\"1m\",\"key_notation\":\"open_key\""),
        "{body}"
    );
    assert!(!v.letter_key_codes, "off unless the build allows them");
    assert!(
        !v.personal_build,
        "the sellable build unless the engine says otherwise"
    );
    // Without a UI, nothing is served outside the API.
    let (code, _) = http(server.addr(), "GET", "/", &[], "");
    assert_eq!(code, 404);
}

const TOKEN: &str = "test-token-0123456789abcdef";

fn with_token() -> ApiOptions {
    ApiOptions {
        token: Some(ApiToken::from_text(TOKEN).unwrap()),
        ..options()
    }
}

/// RL-05: without the token a request that changes something, or reads anything naming a
/// song, is refused with a clear error; with it, it works.
#[test]
fn the_api_needs_its_token() {
    let (server, mut link) = serve("127.0.0.1:0".parse().unwrap(), with_token()).unwrap();
    let addr = server.addr();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop2 = stop.clone();
    let loop_thread = std::thread::spawn(move || {
        while !stop2.load(std::sync::atomic::Ordering::Acquire) {
            if let Some(req) = link.try_recv() {
                let _ = req.reply.send(Ack {
                    request_id: req.command.request_id.clone(),
                    accepted: true,
                    effective_at_s: None,
                    message: "ok".into(),
                });
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let command = r#"{"caller":"t","request_id":"r-1","kind":"veto"}"#;
    let json = ("Content-Type", "application/json");
    let bearer = format!("Bearer {TOKEN}");

    // Without it: refused, saying what to do.
    let (code, body) = http(addr, "POST", "/v1/commands", &[json], command);
    assert_eq!(code, 401, "{body}");
    assert!(body.contains("needs the API token"), "{body}");
    for path in [
        "/v1/status",
        "/v1/library",
        "/v1/transitions",
        "/v1/tracks/ab",
    ] {
        let (code, _) = http(addr, "GET", path, &[], "");
        assert_eq!(code, 401, "{path}");
    }
    // A wrong token is no token.
    let wrong = format!("Bearer {TOKEN}x");
    let (code, _) = http(
        addr,
        "POST",
        "/v1/commands",
        &[json, ("Authorization", &wrong)],
        command,
    );
    assert_eq!(code, 401);
    // The event stream too: the upgrade is refused before it starts.
    let upgrade = [
        ("Upgrade", "websocket"),
        ("Connection", "Upgrade"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    let (code, _) = http(addr, "GET", "/v1/events", &upgrade, "");
    assert_eq!(code, 401);
    let (code, _) = http(
        addr,
        "GET",
        &format!("/v1/events?token={TOKEN}"),
        &upgrade,
        "",
    );
    // Past the token check: this bare client also says `Connection: close`, so the upgrade
    // itself is refused as malformed (400), not for want of the token (the end-to-end tests
    // stream with it).
    assert_eq!(code, 400, "a browser's WebSocket carries it in the query");

    // With it: a command, the status, the library.
    let (code, body) = http(
        addr,
        "POST",
        "/v1/commands",
        &[json, ("Authorization", &bearer)],
        command,
    );
    assert_eq!(code, 200, "{body}");
    let (code, _) = http(addr, "GET", "/v1/status", &[("Authorization", &bearer)], "");
    assert_eq!(code, 200);
    let (code, _) = http(addr, "GET", &format!("/v1/library?token={TOKEN}"), &[], "");
    assert_eq!(code, 200, "an <img> or a WebSocket carries it in the query");

    // Open without it: the notices and the metrics, which name no song.
    for path in ["/v1/licenses", "/v1/metrics"] {
        let (code, _) = http(addr, "GET", path, &[], "");
        assert_eq!(code, 200, "{path}");
    }
    stop.store(true, std::sync::atomic::Ordering::Release);
    loop_thread.join().unwrap();
}

#[test]
fn without_a_token_the_api_is_open_as_before() {
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), options()).unwrap();
    let (code, _) = http(server.addr(), "GET", "/v1/library", &[], "");
    assert_eq!(code, 200);
}

/// Commands are limited per client, generously: a burst passes, a flood is told to wait.
#[test]
fn commands_are_rate_limited() {
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), with_token()).unwrap();
    let bearer = format!("Bearer {TOKEN}");
    let headers = [
        ("Content-Type", "application/json"),
        ("Authorization", bearer.as_str()),
    ];
    // Malformed bodies: answered at once, after the limit is counted.
    let codes: Vec<u16> = (0..150)
        .map(|_| http(server.addr(), "POST", "/v1/commands", &headers, "{").0)
        .collect();
    let limited = codes.iter().filter(|c| **c == 429).count();
    let passed = codes.iter().filter(|c| **c != 429).count();
    assert!(passed >= dj_server::auth::RATE_BURST as usize, "{codes:?}");
    assert!(limited > 0, "a flood is limited: {codes:?}");
    // Reads are not limited.
    let (code, _) = http(
        server.addr(),
        "GET",
        "/v1/status",
        &[("Authorization", &bearer)],
        "",
    );
    assert_eq!(code, 200);
}

/// A stand-in licence check: "good" verifies, anything else does not.
#[derive(Debug, Default)]
struct FakeLicensing {
    stored: std::sync::Mutex<Option<String>>,
}

impl dj_server::Licensing for FakeLicensing {
    fn view(&self) -> dj_server::LicenceView {
        match self.stored.lock().unwrap().as_deref() {
            Some(who) => dj_server::LicenceView {
                checked: true,
                state: dj_server::LicenceState::Licensed,
                licensee: Some(who.to_owned()),
                ..dj_server::LicenceView::default()
            },
            None => dj_server::LicenceView {
                checked: true,
                state: dj_server::LicenceState::Trial,
                trial_days_left: Some(14),
                ..dj_server::LicenceView::default()
            },
        }
    }

    fn add(&self, text: &str) -> dj_server::LicenceAck {
        let accepted = text == "good";
        if accepted {
            *self.stored.lock().unwrap() = Some("A Buyer".into());
        }
        dj_server::LicenceAck {
            accepted,
            message: if accepted { "licensed" } else { "not accepted" }.into(),
            licence: self.view(),
        }
    }
}

/// RL-08: a build without the licence check says "off" and takes no file; one with it shows
/// where it stands and hands a file to the check, behind the token.
#[test]
fn the_licence_is_off_without_the_check_and_added_with_it() {
    let json = ("Content-Type", "application/json");
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), with_token()).unwrap();
    let bearer = format!("Bearer {TOKEN}");
    let auth = ("Authorization", bearer.as_str());
    let (code, body) = http(server.addr(), "GET", "/v1/licence", &[auth], "");
    assert_eq!(code, 200, "{body}");
    let off: dj_server::LicenceView = serde_json::from_str(&body).unwrap();
    assert_eq!(off, dj_server::LicenceView::off());
    assert!(!off.checked);
    let (code, body) = http(
        server.addr(),
        "POST",
        "/v1/licence",
        &[auth, json],
        r#"{"text":"good"}"#,
    );
    assert_eq!(code, 200, "{body}");
    let ack: dj_server::LicenceAck = serde_json::from_str(&body).unwrap();
    assert!(!ack.accepted);
    assert!(ack.message.contains("does not check"), "{}", ack.message);
    drop(server);

    let options = ApiOptions {
        licensing: Some(std::sync::Arc::new(FakeLicensing::default())),
        ..with_token()
    };
    let (server, _link) = serve("127.0.0.1:0".parse().unwrap(), options).unwrap();
    let addr = server.addr();
    // It names a person: the token is needed to read it, and to add one.
    let (code, _) = http(addr, "GET", "/v1/licence", &[], "");
    assert_eq!(code, 401);
    let (code, _) = http(addr, "POST", "/v1/licence", &[json], r#"{"text":"good"}"#);
    assert_eq!(code, 401);
    let (_, body) = http(addr, "GET", "/v1/licence", &[auth], "");
    let trial: dj_server::LicenceView = serde_json::from_str(&body).unwrap();
    assert_eq!(trial.state, dj_server::LicenceState::Trial);
    assert_eq!(trial.trial_days_left, Some(14));
    let (_, body) = http(
        addr,
        "POST",
        "/v1/licence",
        &[auth, json],
        r#"{"text":"bad"}"#,
    );
    let ack: dj_server::LicenceAck = serde_json::from_str(&body).unwrap();
    assert!(!ack.accepted);
    assert_eq!(ack.licence.state, dj_server::LicenceState::Trial);
    // Too long to be a licence: refused before the check sees it.
    let long = serde_json::json!({ "text": "x".repeat(dj_server::licence::MAX_LICENCE_BYTES + 1) })
        .to_string();
    let (_, body) = http(addr, "POST", "/v1/licence", &[auth, json], &long);
    let ack: dj_server::LicenceAck = serde_json::from_str(&body).unwrap();
    assert!(!ack.accepted && ack.message.contains("too long"), "{body}");
    let (_, body) = http(
        addr,
        "POST",
        "/v1/licence",
        &[auth, json],
        r#"{"text":"good"}"#,
    );
    let ack: dj_server::LicenceAck = serde_json::from_str(&body).unwrap();
    assert!(ack.accepted, "{body}");
    assert_eq!(ack.licence.state, dj_server::LicenceState::Licensed);
    let (_, body) = http(addr, "GET", "/v1/licence", &[auth], "");
    let now: dj_server::LicenceView = serde_json::from_str(&body).unwrap();
    assert_eq!(now.licensee.as_deref(), Some("A Buyer"));
}

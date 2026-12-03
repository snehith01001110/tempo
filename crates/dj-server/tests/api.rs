//! The HTTP and WebSocket API against a stand-in control loop.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use dj_core::analysis::MixCapability;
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
    assert_eq!(seen.len(), 1);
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
    // Without a UI, nothing is served outside the API.
    let (code, _) = http(server.addr(), "GET", "/", &[], "");
    assert_eq!(code, 404);
}

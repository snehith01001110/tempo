//! Host and Origin checks in front of the API (M7, UI-06; ADR 0019).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use dj_server::{ApiOptions, serve};

/// A raw request with the given `Host` and extra headers; returns the status code.
fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    host: &str,
    headers: &[(&str, &str)],
) -> u16 {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body = if method == "POST" {
        r#"{"caller":"t","request_id":"r","kind":"status"}"#
    } else {
        ""
    };
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if method == "POST" {
        req.push_str("Content-Type: application/json\r\n");
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out[9..12].parse().unwrap()
}

/// A WebSocket handshake; returns the status code (101 when upgraded).
fn upgrade(addr: SocketAddr, host: &str, origin: Option<&str>) -> u16 {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!(
        "GET /v1/events HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
    );
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = [0u8; 12];
    s.read_exact(&mut buf).unwrap();
    std::str::from_utf8(&buf[9..12]).unwrap().parse().unwrap()
}

fn server(allow_hosts: &[&str], allow_origins: &[&str]) -> dj_server::ApiServer {
    let options = ApiOptions {
        session_id: "s".into(),
        allow_hosts: allow_hosts.iter().map(|s| (*s).to_owned()).collect(),
        allow_origins: allow_origins.iter().map(|s| (*s).to_owned()).collect(),
        ..ApiOptions::default()
    };
    serve("127.0.0.1:0".parse().unwrap(), options).unwrap().0
}

#[test]
fn only_the_servers_own_names_are_accepted_as_host() {
    let server = server(&[], &[]);
    let addr = server.addr();
    let port = addr.port();
    for host in [
        addr.to_string(),
        format!("localhost:{port}"),
        format!("LOCALHOST:{port}"),
        format!("127.0.0.1:{port}"),
    ] {
        assert_eq!(
            request(addr, "GET", "/v1/status", &host, &[]),
            200,
            "{host}"
        );
    }
    for host in [
        format!("evil.example:{port}"),
        "evil.example".to_owned(),
        format!("localhost:{}", port.wrapping_add(1)),
        String::new(),
    ] {
        assert_eq!(
            request(addr, "GET", "/v1/status", &host, &[]),
            403,
            "{host:?}"
        );
    }
}

#[test]
fn extra_hosts_can_be_allowed() {
    let server = server(&["dj.local", "booth:8080"], &[]);
    let addr = server.addr();
    let port = addr.port();
    assert_eq!(
        request(addr, "GET", "/v1/status", &format!("dj.local:{port}"), &[]),
        200
    );
    assert_eq!(request(addr, "GET", "/v1/status", "booth:8080", &[]), 200);
    assert_eq!(request(addr, "GET", "/v1/status", "dj.local:1", &[]), 403);
}

#[test]
fn pages_from_other_origins_are_refused() {
    let server = server(&[], &["http://localhost:5173"]);
    let addr = server.addr();
    let host = addr.to_string();
    let own = format!("http://{addr}");
    let local = format!("http://localhost:{}", addr.port());

    // No Origin: not a browser page (curl, scripts).
    assert_eq!(request(addr, "POST", "/v1/commands", &host, &[]), 503);
    // The API's own page and the allowed dev server.
    for origin in [
        own.as_str(),
        local.as_str(),
        "http://localhost:5173",
        "http://LOCALHOST:5173/",
    ] {
        // 503: allowed through; no control loop answers in this test.
        assert_eq!(
            request(addr, "POST", "/v1/commands", &host, &[("Origin", origin)]),
            503,
            "{origin}"
        );
    }
    // Anyone else.
    for origin in [
        "http://evil.example",
        "null",
        "http://localhost:5174",
        "https://localhost:5173",
    ] {
        assert_eq!(
            request(addr, "POST", "/v1/commands", &host, &[("Origin", origin)]),
            403,
            "{origin}"
        );
        assert_eq!(upgrade(addr, &host, Some(origin)), 403, "{origin}");
    }
    assert_eq!(upgrade(addr, &host, Some(&own)), 101);
    assert_eq!(upgrade(addr, &host, Some("http://localhost:5173")), 101);
    assert_eq!(upgrade(addr, &host, None), 101);
}

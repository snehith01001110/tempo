//! `dj serve --ui`: a built UI served from memory next to the API (M7, UI-05).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use dj_server::{ApiOptions, UiFiles, serve};

/// A raw HTTP/1.1 exchange; returns (status code, lower-cased headers, body).
fn get(addr: SocketAddr, method: &str, path: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code = out[9..12].parse().unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    (code, head.to_lowercase(), body.to_owned())
}

/// A built UI in `root/dist`, and a secret next to it that must never be served.
fn built(root: &Path) -> std::path::PathBuf {
    let dist = root.join("dist");
    std::fs::create_dir_all(dist.join("assets")).unwrap();
    std::fs::write(dist.join("index.html"), "<!doctype html><title>dj</title>").unwrap();
    std::fs::write(dist.join("assets/app-3f9a.js"), "console.log(1)").unwrap();
    std::fs::write(dist.join("assets/app-3f9a.css"), "body{}").unwrap();
    std::fs::write(dist.join("favicon.svg"), "<svg/>").unwrap();
    std::fs::write(root.join("secret.txt"), "do not serve").unwrap();
    dist
}

fn server(ui: UiFiles) -> dj_server::ApiServer {
    let options = ApiOptions {
        session_id: "s".into(),
        ui: Some(ui),
        ..ApiOptions::default()
    };
    serve("127.0.0.1:0".parse().unwrap(), options).unwrap().0
}

#[test]
fn serves_the_ui_its_assets_and_falls_back_to_index() {
    let tmp = tempfile::tempdir().unwrap();
    let ui = UiFiles::load(&built(tmp.path())).unwrap();
    assert_eq!(ui.len(), 4);
    let server = server(ui);
    let addr = server.addr();

    let (code, head, body) = get(addr, "GET", "/");
    assert_eq!(code, 200);
    assert!(body.contains("<title>dj</title>"));
    assert!(head.contains("content-type: text/html"), "{head}");
    assert!(head.contains("cache-control: no-cache"), "{head}");
    assert!(head.contains("x-content-type-options: nosniff"), "{head}");

    let (code, head, body) = get(addr, "GET", "/assets/app-3f9a.js");
    assert_eq!(code, 200);
    assert_eq!(body, "console.log(1)");
    assert!(head.contains("content-type: text/javascript"), "{head}");
    assert!(head.contains("immutable"), "{head}");
    assert!(head.contains("x-content-type-options: nosniff"), "{head}");

    let (_, head, _) = get(addr, "GET", "/assets/app-3f9a.css");
    assert!(head.contains("content-type: text/css"), "{head}");
    let (_, head, _) = get(addr, "GET", "/favicon.svg");
    assert!(head.contains("content-type: image/svg+xml"), "{head}");
    assert!(head.contains("cache-control: no-cache"), "{head}");

    // Client-side routes get the page.
    let (code, _, body) = get(addr, "GET", "/now/playing");
    assert_eq!(code, 200);
    assert!(body.contains("<title>dj</title>"));

    // HEAD has the headers and no body.
    let (code, head, body) = get(addr, "HEAD", "/assets/app-3f9a.js");
    assert_eq!(code, 200);
    assert!(head.contains("content-type: text/javascript"), "{head}");
    assert!(body.is_empty());

    // The API is untouched, and unknown API paths are not the page.
    let (code, _, body) = get(addr, "GET", "/v1/status");
    assert_eq!(code, 200);
    assert!(body.contains("\"session_id\":\"s\""), "{body}");
    let (code, _, body) = get(addr, "GET", "/v1/nope");
    assert_eq!(code, 404);
    assert!(!body.contains("<title>"), "{body}");
    let (code, _, _) = get(addr, "POST", "/somewhere");
    assert_eq!(code, 405);
}

#[test]
fn no_path_leaves_the_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let server = server(UiFiles::load(&built(tmp.path())).unwrap());
    for path in [
        "/../secret.txt",
        "/assets/../../secret.txt",
        "/%2e%2e/secret.txt",
        "/..%2fsecret.txt",
        "//secret.txt",
    ] {
        let (_, _, body) = get(server.addr(), "GET", path);
        assert!(!body.contains("do not serve"), "{path} leaked the secret");
    }
}

#[test]
fn a_directory_without_index_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("app.js"), "x").unwrap();
    let err = UiFiles::load(tmp.path()).unwrap_err();
    assert!(err.to_string().contains("index.html"), "{err}");
    let err = UiFiles::load(&tmp.path().join("missing")).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

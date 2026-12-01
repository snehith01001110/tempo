//! Which hosts and origins may reach the API (ADR 0019).
//!
//! The API has no authentication and trusts its callers. Two checks keep a web page in the
//! operator's browser from becoming such a caller:
//!
//! - **Host.** A request must name the server by the address it is bound to, `localhost`, or
//!   `127.0.0.1` (plus `--allow-host` names). This defeats DNS rebinding, where a hostile
//!   name is pointed at 127.0.0.1 so that its page becomes same-origin with the API.
//! - **Origin.** A request that carries an `Origin` must come from an allowed one: the
//!   server's own (the UI it serves) or an `--allow-origin` (the Vite dev server). WebSocket
//!   upgrades are not covered by CORS, so without this any page could open `/v1/events`.
//!   A request without `Origin` is not from a browser page (curl, scripts) and passes.

use std::net::SocketAddr;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The allowed `Host` and `Origin` values, lower case.
#[derive(Clone, Debug)]
pub(crate) struct Guard {
    hosts: Vec<String>,
    origins: Vec<String>,
}

impl Guard {
    /// Allows the bound address, `localhost` and `127.0.0.1` on its port, plus `extra_hosts`
    /// (a name, or a name with a port) and `extra_origins` (full origins such as
    /// `http://localhost:5173`).
    pub(crate) fn new(bound: SocketAddr, extra_hosts: &[String], extra_origins: &[String]) -> Self {
        let port = bound.port();
        let mut hosts = vec![
            bound.to_string(),
            format!("localhost:{port}"),
            format!("127.0.0.1:{port}"),
            format!("[::1]:{port}"),
        ];
        for h in extra_hosts {
            let h = h.trim().to_ascii_lowercase();
            if h.is_empty() {
                continue;
            }
            // A bare name means "on the API's port".
            let has_port = h
                .rsplit_once(':')
                .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
                && !h.ends_with(']');
            hosts.push(if has_port { h } else { format!("{h}:{port}") });
        }
        hosts.iter_mut().for_each(|h| h.make_ascii_lowercase());
        hosts.sort();
        hosts.dedup();
        let mut origins: Vec<String> = hosts.iter().map(|h| format!("http://{h}")).collect();
        origins.extend(
            extra_origins
                .iter()
                .map(|o| o.trim().trim_end_matches('/').to_ascii_lowercase())
                .filter(|o| !o.is_empty()),
        );
        origins.sort();
        origins.dedup();
        Self { hosts, origins }
    }

    fn host_allowed(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        self.hosts.contains(&host)
    }

    fn origin_allowed(&self, origin: &str) -> bool {
        let origin = origin.trim_end_matches('/').to_ascii_lowercase();
        self.origins.contains(&origin)
    }
}

/// Refuses requests whose `Host` or `Origin` is not allowed, with `403`.
pub(crate) async fn check(State(guard): State<Guard>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    match host {
        Some(h) if guard.host_allowed(h) => {}
        _ => {
            return (
                StatusCode::FORBIDDEN,
                "host not allowed; use the address dj serve printed, or --allow-host",
            )
                .into_response();
        }
    }
    if let Some(origin) = headers.get(header::ORIGIN)
        && !origin.to_str().is_ok_and(|o| guard.origin_allowed(o))
    {
        return (
            StatusCode::FORBIDDEN,
            "origin not allowed; serve the UI with --ui, or add it with --allow-origin",
        )
            .into_response();
    }
    next.run(request).await
}

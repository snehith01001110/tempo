//! The HTTP and WebSocket API (ADR 0016).
//!
//! Runs on its own thread with its own async runtime, never on the audio path. It talks to the
//! control loop through two channels: requests with a one-shot reply ([`ControlLink::try_recv`],
//! non-blocking) and a status snapshot the loop publishes ([`ControlLink::publish`]).
//!
//! - `POST /v1/commands`: a [`ApiCommand`] in, the [`Ack`] out.
//! - `GET /v1/status`: the latest [`StatusView`].
//! - `GET /v1/metrics`: Prometheus text format.
//! - `GET /v1/library`: the playable tracks ([`LibraryView`]), from memory.
//! - Anything else: the built UI when one was given ([`UiFiles`]), else `404`. An unknown path
//!   under `/v1` is always `404`.
//! - `GET /v1/events`: WebSocket; a [`StatusView`] JSON message on every change, and at least
//!   once every [`HEARTBEAT`] while nothing changes.

use std::net::SocketAddr;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use dj_core::transition::TemplateKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot, watch};

use crate::guard::{self, Guard};
use crate::library::{LibraryTrack, LibraryView};
use crate::session::Ack;
use crate::ui::UiFiles;

/// How long a command waits for the control loop before the API answers 503.
const REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// Commands that may wait for the control loop.
const QUEUE: usize = 64;
/// The longest a WebSocket client goes without a message. Silence longer than this means the
/// connection is gone; a status that repeats means the engine is reachable but not advancing.
pub const HEARTBEAT: Duration = Duration::from_secs(1);
/// Status times are published on this grid, in seconds, so that a status changes at most
/// this often while a set plays.
pub const STATUS_STEP_S: f64 = 0.1;

/// The output sample a status published at `rendered` describes: `rendered` rounded to the
/// [`STATUS_STEP_S`] grid. Everything in one published status is computed at this sample, so
/// that the set clock and the track position change on the same tick.
pub fn status_sample(rendered: u64, sample_rate_hz: u32) -> u64 {
    let step = STATUS_STEP_S * f64::from(sample_rate_hz);
    ((rendered as f64 / step).round() * step) as u64
}

/// What an API command asks for. Tracks are given by id (hex) or by file name (or its start);
/// the control loop resolves them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ApiKind {
    /// The track is the very next one mixed in.
    PlayNext {
        /// Track id or name.
        track: String,
    },
    /// Reach the track within `within` tracks.
    PlaySoon {
        /// Track id or name.
        track: String,
        /// Deadline in tracks (default from config).
        within: Option<u32>,
    },
    /// Leave the current track early, or finish a running transition early.
    Skip,
    /// Change nothing; acknowledge with the current revision.
    Status,
}

/// A command as it arrives over HTTP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ApiCommand {
    /// Who sends it.
    pub caller: String,
    /// Caller-chosen id, echoed in the acknowledgement.
    pub request_id: String,
    /// Applied once per key; repeats get the first acknowledgement. The `Idempotency-Key`
    /// header fills it when the body leaves it out.
    #[serde(default)]
    pub idempotency_key: Option<String>,
    /// What is asked.
    #[serde(flatten)]
    pub kind: ApiKind,
}

/// A command handed to the control loop, with where to send the acknowledgement.
#[derive(Debug)]
pub struct ApiRequest {
    /// The command.
    pub command: ApiCommand,
    /// Reply channel; dropping it answers 503.
    pub reply: oneshot::Sender<Ack>,
}

/// A track as the API shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackView {
    /// Content hash, hex.
    pub id: String,
    /// File name without extension.
    pub name: String,
    /// Title tag, if the file has one.
    pub title: Option<String>,
    /// Artist tag, if the file has one.
    pub artist: Option<String>,
}

/// The track playing, and where it is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayingView {
    /// The track.
    pub track: TrackView,
    /// Position in the track's audio, in seconds. `null` while a transition into the track
    /// has begun but its audio has not (a tempo ramp or an echo build comes first).
    pub position_s: Option<f64>,
    /// Length of the track's audio, in seconds, when known.
    pub duration_s: Option<f64>,
}

/// A pending operator request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestView {
    /// The requested track.
    pub track: TrackView,
    /// For `play_soon`: how many more tracks it may take to arrive. `null` for `play_next`.
    pub within: Option<u32>,
}

/// A transition as the API shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransitionView {
    /// The transition technique.
    pub template: TemplateKind,
    /// Outgoing track.
    pub from: TrackView,
    /// Incoming track.
    pub to: TrackView,
    /// Output time it starts (or started), in seconds.
    pub start_s: f64,
    /// Output time the outgoing track is out, in seconds.
    pub outgoing_end_s: f64,
}

/// Engine and session health.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricsView {
    /// Device underruns since start.
    pub xruns: u64,
    /// Fewest frames left in the render ring at a device callback, over the last second.
    pub ring_low_frames: u64,
    /// Ring capacity, in frames.
    pub ring_capacity_frames: u64,
    /// 99th percentile of block render time, in µs.
    pub render_p99_us: u64,
    /// Longest block render time, in µs.
    pub render_max_us: u64,
    /// Real-time budget of one block, in µs.
    pub block_budget_us: u64,
    /// Deepest limiter gain reduction over the last second, in dB.
    pub limiter_reduction_db: f32,
    /// Stretcher re-seeks (planner bugs).
    pub resyncs: u64,
    /// Plans that failed to compile, and dead-air interventions.
    pub plan_errors: u64,
    /// Timelines dropped because the renderer's queue was full.
    pub dropped_timelines: u64,
}

/// What the control loop publishes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusView {
    /// Identifies the server process. It changes when `dj serve` restarts (including
    /// `--resume`), when output time and `revision` start again from zero.
    pub session_id: String,
    /// Output position, in seconds since the set (or the resumed set) started.
    pub now_s: f64,
    /// Timeline revision.
    pub revision: u64,
    /// The track playing. `null` before the control loop first publishes.
    pub playing: Option<PlayingView>,
    /// The transition in progress.
    pub transition: Option<TransitionView>,
    /// The next transitions.
    pub upcoming: Vec<TransitionView>,
    /// Pending operator requests, in the order they will play.
    pub requests: Vec<RequestView>,
    /// Health counters.
    pub metrics: MetricsView,
}

/// What the API is started with.
#[derive(Clone, Debug, Default)]
pub struct ApiOptions {
    /// Identifies this process in every status ([`StatusView::session_id`]).
    pub session_id: String,
    /// The playable tracks, for `GET /v1/library`.
    pub library: Vec<LibraryTrack>,
    /// A built UI to serve outside `/v1`.
    pub ui: Option<UiFiles>,
    /// More names the API may be reached by (`Host`), besides its bound address,
    /// `localhost` and `127.0.0.1`. A name without a port means the API's port.
    pub allow_hosts: Vec<String>,
    /// More origins whose pages may call the API, besides the API's own (for example the
    /// Vite dev server, `http://localhost:5173`).
    pub allow_origins: Vec<String>,
}

/// The control loop's side of the API.
pub struct ControlLink {
    requests: mpsc::Receiver<ApiRequest>,
    status: watch::Sender<StatusView>,
    session_id: String,
}

impl ControlLink {
    /// The next waiting command, if any. Never blocks.
    pub fn try_recv(&mut self) -> Option<ApiRequest> {
        self.requests.try_recv().ok()
    }

    /// Publishes a new status (WebSocket clients see it if it changed). Its `session_id` is
    /// set to this server's.
    pub fn publish(&self, mut view: StatusView) {
        view.session_id.clone_from(&self.session_id);
        self.status.send_if_modified(|old| {
            if *old == view {
                false
            } else {
                *old = view;
                true
            }
        });
    }
}

/// The running API server. Dropping it shuts the server down.
pub struct ApiServer {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl ApiServer {
    /// The address it listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[derive(Clone)]
struct AppState {
    requests: mpsc::Sender<ApiRequest>,
    status: watch::Receiver<StatusView>,
    library: Arc<LibraryView>,
    ui: Option<Arc<UiFiles>>,
}

/// Binds `listen` (errors surface here) and starts the API on its own thread.
pub fn serve(listen: SocketAddr, options: ApiOptions) -> std::io::Result<(ApiServer, ControlLink)> {
    let std_listener = std::net::TcpListener::bind(listen)?;
    std_listener.set_nonblocking(true)?;
    let addr = std_listener.local_addr()?;
    // Checked against the address the listener got (port 0 binds a real port).
    let guard = Guard::new(addr, &options.allow_hosts, &options.allow_origins);
    let (req_tx, req_rx) = mpsc::channel(QUEUE);
    // Until the control loop first publishes, clients already see this process's id.
    let (status_tx, status_rx) = watch::channel(StatusView {
        session_id: options.session_id.clone(),
        ..StatusView::default()
    });
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let state = AppState {
        requests: req_tx,
        status: status_rx,
        library: Arc::new(LibraryView {
            session_id: options.session_id.clone(),
            tracks: options.library,
        }),
        ui: options.ui.map(Arc::new),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let thread = std::thread::Builder::new()
        .name("dj-api".into())
        .spawn(move || {
            runtime.block_on(async move {
                let Ok(listener) = tokio::net::TcpListener::from_std(std_listener) else {
                    return;
                };
                let app = Router::new()
                    .route("/v1/commands", post(command))
                    .route("/v1/status", get(status))
                    .route("/v1/metrics", get(metrics))
                    .route("/v1/events", get(events))
                    .route("/v1/library", get(library))
                    .fallback(fallback)
                    .with_state(state)
                    .layer(axum::middleware::from_fn_with_state(guard, guard::check));
                let _ = axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = shutdown_rx.await;
                    })
                    .await;
            });
        })?;
    Ok((
        ApiServer {
            addr,
            shutdown: Some(shutdown_tx),
            thread: Some(thread),
        },
        ControlLink {
            requests: req_rx,
            status: status_tx,
            session_id: options.session_id,
        },
    ))
}

async fn command(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(mut cmd): axum::Json<ApiCommand>,
) -> Response {
    if cmd.idempotency_key.is_none() {
        cmd.idempotency_key = headers
            .get("idempotency-key")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
    }
    let (tx, rx) = oneshot::channel();
    if state
        .requests
        .try_send(ApiRequest {
            command: cmd,
            reply: tx,
        })
        .is_err()
    {
        return (StatusCode::SERVICE_UNAVAILABLE, "control loop busy").into_response();
    }
    match tokio::time::timeout(REPLY_TIMEOUT, rx).await {
        Ok(Ok(ack)) => axum::Json(ack).into_response(),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            "control loop did not answer",
        )
            .into_response(),
    }
}

async fn fallback(State(state): State<AppState>, method: Method, uri: Uri) -> Response {
    let path = uri.path();
    if path == "/v1" || path.starts_with("/v1/") {
        return (StatusCode::NOT_FOUND, "no such API endpoint").into_response();
    }
    match &state.ui {
        Some(ui) => ui.respond(&method, &uri),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn library(State(state): State<AppState>) -> Response {
    axum::Json(state.library.as_ref().clone()).into_response()
}

async fn status(State(state): State<AppState>) -> Response {
    axum::Json(state.status.borrow().clone()).into_response()
}

async fn metrics(State(state): State<AppState>) -> Response {
    let v = state.status.borrow().clone();
    let m = &v.metrics;
    let lines = [
        ("dj_position_seconds", "Output position.", v.now_s),
        (
            "dj_timeline_revision",
            "Timeline revision playing.",
            v.revision as f64,
        ),
        ("dj_xruns_total", "Device underruns.", m.xruns as f64),
        (
            "dj_ring_low_frames",
            "Fewest frames left in the render ring over the last second.",
            m.ring_low_frames as f64,
        ),
        (
            "dj_ring_capacity_frames",
            "Render ring capacity.",
            m.ring_capacity_frames as f64,
        ),
        (
            "dj_render_p99_microseconds",
            "99th percentile block render time.",
            m.render_p99_us as f64,
        ),
        (
            "dj_render_max_microseconds",
            "Longest block render time.",
            m.render_max_us as f64,
        ),
        (
            "dj_block_budget_microseconds",
            "Real-time budget of one block.",
            m.block_budget_us as f64,
        ),
        (
            "dj_limiter_reduction_db",
            "Deepest limiter gain reduction over the last second.",
            f64::from(m.limiter_reduction_db),
        ),
        (
            "dj_stretcher_resyncs_total",
            "Stretcher re-seeks.",
            m.resyncs as f64,
        ),
        (
            "dj_plan_errors_total",
            "Plans not applied and dead-air interventions.",
            m.plan_errors as f64,
        ),
        (
            "dj_dropped_timelines_total",
            "Timelines dropped by the renderer.",
            m.dropped_timelines as f64,
        ),
    ];
    let mut body = String::new();
    for (name, help, value) in lines {
        body.push_str(&format!(
            "# HELP {name} {help}\n# TYPE {name} gauge\n{name} {value}\n"
        ));
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], body).into_response()
}

async fn events(State(state): State<AppState>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| stream_status(socket, state.status))
}

async fn stream_status(mut socket: WebSocket, mut status: watch::Receiver<StatusView>) {
    loop {
        let view = status.borrow_and_update().clone();
        let Ok(text) = serde_json::to_string(&view) else {
            return;
        };
        if socket.send(Message::Text(text.into())).await.is_err() {
            return;
        }
        // The next change, or the same status again after a heartbeat's silence.
        if let Ok(Err(_)) = tokio::time::timeout(HEARTBEAT, status.changed()).await {
            // The control loop has gone.
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_samples_fall_on_a_tenth_of_a_second() {
        let sr = 48_000;
        // Every 20 ms tick inside one 100 ms window describes the same sample.
        let window: Vec<u64> = (0..5)
            .map(|k| status_sample(96_000 - 2_399 + k * 960, sr))
            .collect();
        assert!(window.iter().all(|s| *s == 96_000), "{window:?}");
        assert_eq!(status_sample(96_000 + 2_401, sr), 100_800);
        assert_eq!(status_sample(0, sr), 0);
    }
}

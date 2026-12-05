//! The HTTP and WebSocket API (ADR 0016).
//!
//! Runs on its own thread with its own async runtime, never on the audio path. It talks to the
//! control loop through two channels: requests with a one-shot reply ([`ControlLink::try_recv`],
//! non-blocking) and a status snapshot the loop publishes ([`ControlLink::publish`]).
//!
//! - `POST /v1/commands`: a [`ApiCommand`] in, the [`Ack`] out.
//! - `GET /v1/status`: the latest [`StatusView`].
//! - `GET /v1/metrics`: Prometheus text format.
//! - `GET /v1/licenses`: the third-party notices ([`crate::notices`]), plain text.
//! - `GET /v1/library`: the playable tracks ([`LibraryView`]), from memory.
//! - `POST /v1/feedback`: a rating of a transition ([`FeedbackCommand`]), the [`Ack`] out.
//! - `GET /v1/feedback/summary`: transitions played and rated ([`FeedbackCounts`]).
//! - `GET /v1/tracks/{id}`: a track's detail ([`crate::TrackDetailView`]), made from its
//!   analysis when asked.
//! - `GET /v1/tracks/{id}/waveform`: its waveform bytes (ADR 0028), read on the blocking pool.
//! - `GET /v1/tracks/{id}/stems/waveform`: its stem waveforms in the same layout (ST-04).
//! - `GET /v1/tracks/{id}/art`: its artwork (JPEG or PNG), read on the blocking pool.
//! - `GET /v1/transitions/{id}`: a transition's detail ([`crate::TransitionDetailView`]), as
//!   the control loop last built it.
//! - `POST /v1/library/folder`: play the music in a folder ([`FolderCommand`]).
//! - `POST /v1/library/pick`: open the folder picker on the engine's machine, then the same.
//! - `POST /v1/stop`, `POST /v1/play`: stop the music, and play it again or resume it.
//! - `GET /v1/licence`, `POST /v1/licence`: the product licence ([`crate::licence`]): where it
//!   stands, and adding a licence file. A build without the licence check answers "off".
//! - Anything else: the built UI when one was given ([`UiFiles`]), else `404`. An unknown path
//!   under `/v1` is always `404`.
//! - `GET /v1/events`: WebSocket; a [`StatusView`] JSON message on every change, and at least
//!   once every [`HEARTBEAT`] while nothing changes.
//!
//! Everything under `/v1/` but the licences and the metrics needs the API token, and commands
//! are rate-limited per client ([`crate::auth`]).

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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

use crate::assets::TrackAssets;
use crate::feedback::{FeedbackCommand, FeedbackCounts, FeedbackRequest, RatingView};
use crate::folder::{
    FolderAck, FolderCommand, LibraryStatus, MusicAction, MusicRequest, PlayCommand,
};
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
    /// Take this song from the DJ's shortlist: it is mixed in next (HU-06).
    Take {
        /// Track id or name.
        track: String,
    },
    /// Not this song (default: the planned next one): the DJ leaves it out of its own choices
    /// for `planner.requests.veto_songs` songs.
    Veto {
        /// Track id or name; omitted means the planned next song.
        #[serde(default)]
        track: Option<String>,
    },
    /// The next transition uses this technique, if the pair allows it.
    Technique {
        /// The technique.
        template: TemplateKind,
    },
    /// Play at this style from the next transition planned (TX-10): 0 regular to 1 funky.
    /// `POST /v1/style` sends it too.
    Style {
        /// The style, 0 to 1.
        value: crate::session::StyleValue,
    },
}

/// `POST /v1/style`: the set's style (TX-10, ADR 0036).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StyleCommand {
    /// The style, 0 (regular) to 1 (funky).
    pub value: crate::session::StyleValue,
    /// Who sends it (default `api`).
    #[serde(default)]
    pub caller: Option<String>,
    /// Caller-chosen id, echoed in the acknowledgement (default `style`).
    #[serde(default)]
    pub request_id: Option<String>,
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
    /// Seconds of the track's audio per output second now (1 at its own speed); `null` when
    /// its audio has not started.
    #[serde(default)]
    pub rate: Option<f64>,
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
    /// `"<session_id>:<n>"`: the set's `n`-th transition, counting from 1 (ADR 0027). A
    /// planned transition keeps its id while its recipe may change.
    pub id: String,
    /// Hash of what the DJ will do (technique, mix points, lengths, tempo): `(id, recipe)`
    /// names exactly what was shown or rated.
    pub recipe: String,
    /// The transition technique.
    pub template: TemplateKind,
    /// Outgoing track.
    pub from: TrackView,
    /// Incoming track.
    pub to: TrackView,
    /// Output time it starts (or started), in seconds.
    pub start_s: f64,
    /// Output time of its pivot (where the outgoing track hands over), in seconds.
    pub pivot_s: f64,
    /// Output time the outgoing track is out, in seconds.
    pub outgoing_end_s: f64,
    /// Output time it is over (the incoming track plays alone), in seconds.
    pub end_s: f64,
    /// The host's rating, if given (ADR 0027).
    #[serde(default)]
    pub rating: Option<RatingView>,
    /// Output time until which it can be rated, in seconds; `null` when it cannot be (yet, or
    /// any more).
    #[serde(default)]
    pub rateable_until_s: Option<f64>,
    /// What links its incoming song to the set, when a link helped choose it (TX-11, ADR
    /// 0036): its kind and its words (at most five), what the show's link caption says.
    #[serde(default)]
    pub link: Option<dj_core::transition::SongLink>,
}

/// A skip waiting to start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PendingSkipView {
    /// The transition the DJ chose.
    pub transition: TransitionView,
    /// Skip was pressed again: it was moved sooner, and another press changes nothing.
    pub sooner: bool,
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
    /// Momentary loudness of the output (400 ms, K-weighted), LUFS, as heard at `heard_s`
    /// give or take 0.1 s.
    #[serde(default)]
    pub output_lufs: f32,
    /// Sample peak of the output's last 100 ms, dBFS.
    #[serde(default)]
    pub output_peak_db: f32,
    /// Stretcher re-seeks (planner bugs).
    pub resyncs: u64,
    /// Plans that failed to compile, and dead-air interventions.
    pub plan_errors: u64,
    /// Timelines dropped because the renderer's queue was full.
    pub dropped_timelines: u64,
    /// Times the system refused the render thread its real-time policy; it then renders as an
    /// ordinary thread (ADR 0038). Zero when the policy holds.
    #[serde(default)]
    pub realtime_refused: u64,
    /// The render thread joined the output device's audio workgroup (ADR 0038).
    #[serde(default)]
    pub in_audio_workgroup: bool,
    /// Frames per device callback, as the device was opened; `null` when the device chose.
    #[serde(default)]
    pub device_buffer_frames: Option<u32>,
    /// The output device's rate, Hz; `null` while it is closed (ADR 0044).
    #[serde(default)]
    pub device_rate_hz: Option<u32>,
    /// The output device's channels; `null` while it is closed.
    #[serde(default)]
    pub device_channels: Option<u16>,
    /// The device runs at another rate than the engine, so the output is resampled.
    #[serde(default)]
    pub device_resampled: bool,
    /// Why the output device cannot be (re)opened, while it stays closed; `null` when it plays.
    #[serde(default)]
    pub device_error: Option<String>,
    /// Times the output device was reopened after a loss or a change of output device.
    #[serde(default)]
    pub device_reopens: u64,
    /// Pages the engine's process read back from disk since it started (major page faults):
    /// how a shortage of memory reaches the audio. Rising while a set plays is a warning.
    #[serde(default)]
    pub page_ins: u64,
    /// Bytes of decoded mixes the engine holds now (PF-04).
    #[serde(default)]
    pub audio_bytes: u64,
    /// Bytes of decoded stems the engine holds now.
    #[serde(default)]
    pub stem_bytes: u64,
    /// The budget for decoded mixes, bytes (`engine.memory.mixes_mb`).
    #[serde(default)]
    pub audio_budget_bytes: u64,
    /// Songs the set plans past the one coming in: 2, or 1 while the songs would not fit
    /// the budget (very long tracks). Audio is never dropped to stay inside it.
    #[serde(default)]
    pub plan_ahead: u32,
}

/// What the control loop publishes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusView {
    /// Identifies the server process. It changes when `dj serve` restarts (including
    /// `--resume`), when output time and `revision` start again from zero.
    pub session_id: String,
    /// Output position, in seconds since the set (or the resumed set) started. Everything in
    /// the status is computed at this rendered time, up to 0.2 s before it is heard.
    pub now_s: f64,
    /// The output time leaving for the device now, seconds: what is heard (less the device's
    /// own small latency). It trails `now_s` by the render look-ahead.
    #[serde(default)]
    pub heard_s: f64,
    /// Timeline revision.
    pub revision: u64,
    /// The track playing. `null` before the control loop first publishes.
    pub playing: Option<PlayingView>,
    /// The transition in progress.
    pub transition: Option<TransitionView>,
    /// The transition that finished most recently, until the next one starts.
    #[serde(default)]
    pub last_transition: Option<TransitionView>,
    /// The next transitions.
    pub upcoming: Vec<TransitionView>,
    /// Pending operator requests, in the order they will play.
    pub requests: Vec<RequestView>,
    /// A skip waiting to start: what the DJ will do (ADR 0026).
    #[serde(default)]
    pub pending_skip: Option<PendingSkipView>,
    /// The style the set plays at, 0 (regular) to 1 (funky) (TX-10); `null` before a set
    /// plays.
    #[serde(default)]
    pub style: Option<f64>,
    /// The music folder: none yet, being analysed, playing, or failed.
    pub library: LibraryStatus,
    /// Health counters.
    pub metrics: MetricsView,
    /// Transitions played and rated, this set and in all (FB-08).
    #[serde(default)]
    pub feedback: FeedbackCounts,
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
    /// The token a request must carry (ADR 0019, [`crate::auth`]); `None` turns the check
    /// off (`dj serve --no-token`, development and tests only).
    pub token: Option<crate::auth::ApiToken>,
    /// Whether the console may offer number-and-letter key codes
    /// ([`LibraryView::letter_key_codes`]); the personal build only (ADR 0041).
    pub letter_key_codes: bool,
    /// Whether this engine is the personal build ([`LibraryView::personal_build`], ADR 0024).
    pub personal_build: bool,
    /// The licence check, in a build that has one (RL-08); `None`: everything is unlocked and
    /// `GET /v1/licence` says so.
    pub licensing: Option<Arc<dyn crate::licence::Licensing>>,
}

/// The control loop's side of the API.
pub struct ControlLink {
    requests: mpsc::Receiver<ApiRequest>,
    feedback: mpsc::Receiver<FeedbackRequest>,
    music: mpsc::Receiver<MusicRequest>,
    status: watch::Sender<StatusView>,
    library: watch::Sender<Arc<LibraryView>>,
    assets: watch::Sender<Arc<TrackAssets>>,
    transitions: watch::Sender<Arc<TransitionMap>>,
    set_log: watch::Sender<Arc<crate::transition_detail::SetLogView>>,
    session_id: String,
    letter_key_codes: bool,
    personal_build: bool,
}

/// Transition details by id.
pub type TransitionMap =
    std::collections::HashMap<String, Arc<crate::transition_detail::TransitionDetailView>>;

impl ControlLink {
    /// Replaces what `GET /v1/transitions` lists: this set's played transitions.
    pub fn set_log(&self, mut log: crate::transition_detail::SetLogView) {
        log.session_id.clone_from(&self.session_id);
        self.set_log.send_replace(Arc::new(log));
    }

    /// Replaces the transitions `GET /v1/transitions/{id}` answers for.
    pub fn set_transitions(&self, map: TransitionMap) {
        self.transitions.send_replace(Arc::new(map));
    }

    /// Replaces how the API serves the tracks of the set now playing (detail, waveform, art).
    pub fn set_assets(&self, assets: TrackAssets) {
        self.assets.send_replace(Arc::new(assets));
    }

    /// The next waiting command, if any. Never blocks.
    pub fn try_recv(&mut self) -> Option<ApiRequest> {
        self.requests.try_recv().ok()
    }

    /// The next rating a client sent, if any. Never blocks.
    pub fn try_recv_feedback(&mut self) -> Option<FeedbackRequest> {
        self.feedback.try_recv().ok()
    }

    /// The next music action a client asked for (a folder, play, stop), if any. Never blocks.
    pub fn try_recv_music(&mut self) -> Option<MusicRequest> {
        self.music.try_recv().ok()
    }

    /// A new set has started: statuses and the library carry `session_id` from now on.
    pub fn set_session_id(&mut self, session_id: String) {
        self.library.send_modify(|lib| {
            let mut next = (**lib).clone();
            next.session_id.clone_from(&session_id);
            *lib = Arc::new(next);
        });
        self.session_id = session_id;
    }

    /// Replaces what `GET /v1/library` lists: the tracks of the set now playing.
    pub fn set_library(&self, folder: Option<String>, tracks: Vec<LibraryTrack>) {
        let session_id = self.session_id.clone();
        self.library.send_replace(Arc::new(LibraryView {
            session_id,
            folder,
            tracks,
            letter_key_codes: self.letter_key_codes,
            personal_build: self.personal_build,
        }));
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
    feedback: mpsc::Sender<FeedbackRequest>,
    music: mpsc::Sender<MusicRequest>,
    status: watch::Receiver<StatusView>,
    library: watch::Receiver<Arc<LibraryView>>,
    assets: watch::Receiver<Arc<TrackAssets>>,
    transitions: watch::Receiver<Arc<TransitionMap>>,
    set_log: watch::Receiver<Arc<crate::transition_detail::SetLogView>>,
    ui: Option<Arc<UiFiles>>,
    /// A folder picker is open; a second one is refused.
    picking: Arc<AtomicBool>,
    licensing: Option<Arc<dyn crate::licence::Licensing>>,
}

/// Binds `listen` (errors surface here) and starts the API on its own thread.
pub fn serve(listen: SocketAddr, options: ApiOptions) -> std::io::Result<(ApiServer, ControlLink)> {
    let std_listener = std::net::TcpListener::bind(listen)?;
    std_listener.set_nonblocking(true)?;
    let addr = std_listener.local_addr()?;
    // Checked against the address the listener got (port 0 binds a real port).
    let guard = Guard::new(addr, &options.allow_hosts, &options.allow_origins);
    let auth = crate::auth::Auth::new(options.token.clone());
    let (req_tx, req_rx) = mpsc::channel(QUEUE);
    let (music_tx, music_rx) = mpsc::channel(4);
    let (feedback_tx, feedback_rx) = mpsc::channel(QUEUE);
    let (assets_tx, assets_rx) = watch::channel(Arc::new(TrackAssets::default()));
    let (transitions_tx, transitions_rx) = watch::channel(Arc::new(TransitionMap::new()));
    let (set_log_tx, set_log_rx) =
        watch::channel(Arc::new(crate::transition_detail::SetLogView::default()));
    let (library_tx, library_rx) = watch::channel(Arc::new(LibraryView {
        session_id: options.session_id.clone(),
        folder: None,
        tracks: options.library,
        letter_key_codes: options.letter_key_codes,
        personal_build: options.personal_build,
    }));
    // Until the control loop first publishes, clients already see this process's id.
    let (status_tx, status_rx) = watch::channel(StatusView {
        session_id: options.session_id.clone(),
        ..StatusView::default()
    });
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let state = AppState {
        requests: req_tx,
        feedback: feedback_tx,
        music: music_tx,
        status: status_rx,
        library: library_rx,
        assets: assets_rx,
        transitions: transitions_rx,
        set_log: set_log_rx,
        ui: options.ui.map(Arc::new),
        picking: Arc::new(AtomicBool::new(false)),
        licensing: options.licensing.clone(),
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
                    .route("/v1/style", post(style))
                    .route("/v1/feedback", post(feedback))
                    .route("/v1/feedback/summary", get(feedback_summary))
                    .route("/v1/tracks/{id}", get(track_detail))
                    .route("/v1/tracks/{id}/waveform", get(track_waveform))
                    .route("/v1/tracks/{id}/stems/waveform", get(track_stem_waveform))
                    .route("/v1/tracks/{id}/art", get(track_art))
                    .route("/v1/transitions", get(set_log))
                    .route("/v1/transitions/{id}", get(transition_detail))
                    .route("/v1/status", get(status))
                    .route("/v1/metrics", get(metrics))
                    .route("/v1/licenses", get(licenses))
                    .route("/v1/events", get(events))
                    .route("/v1/library", get(library))
                    .route("/v1/library/folder", post(choose_folder))
                    .route("/v1/library/pick", post(pick_folder))
                    .route("/v1/play", post(play))
                    .route("/v1/stop", post(stop))
                    .route("/v1/licence", get(licence).post(add_licence))
                    .fallback(fallback)
                    .with_state(state)
                    .layer(axum::middleware::from_fn_with_state(
                        auth,
                        crate::auth::check,
                    ))
                    .layer(axum::middleware::from_fn_with_state(guard, guard::check));
                let app = app.into_make_service_with_connect_info::<SocketAddr>();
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
            feedback: feedback_rx,
            music: music_rx,
            status: status_tx,
            library: library_tx,
            assets: assets_tx,
            transitions: transitions_tx,
            set_log: set_log_tx,
            session_id: options.session_id,
            letter_key_codes: options.letter_key_codes,
            personal_build: options.personal_build,
        },
    ))
}

/// `POST /v1/style`: the style as a command (TX-10).
async fn style(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<StyleCommand>,
) -> Response {
    let cmd = ApiCommand {
        caller: body.caller.unwrap_or_else(|| "api".to_owned()),
        request_id: body.request_id.unwrap_or_else(|| "style".to_owned()),
        idempotency_key: None,
        kind: ApiKind::Style { value: body.value },
    };
    command(State(state), headers, axum::Json(cmd)).await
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

async fn feedback(
    State(state): State<AppState>,
    axum::Json(cmd): axum::Json<FeedbackCommand>,
) -> Response {
    let (tx, rx) = oneshot::channel();
    if state
        .feedback
        .try_send(FeedbackRequest {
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

fn parse_track(id: &str) -> Option<dj_core::ids::TrackId> {
    use std::str::FromStr;
    dj_core::ids::Digest::from_str(id)
        .ok()
        .map(dj_core::ids::TrackId)
}

async fn track_detail(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let assets = state.assets.borrow().clone();
    let (Some(track), Some(fetch)) = (parse_track(&id), assets.detail.clone()) else {
        return (StatusCode::NOT_FOUND, "no such track in the set").into_response();
    };
    // Its analysis is read from the library: on the blocking pool.
    match tokio::task::spawn_blocking(move || fetch(track)).await {
        Ok(Some(d)) => axum::Json(d.as_ref().clone()).into_response(),
        _ => (StatusCode::NOT_FOUND, "no such track in the set").into_response(),
    }
}

/// Query of `/v1/tracks/{id}/waveform`.
#[derive(Debug, Default, Deserialize)]
struct WaveformQuery {
    v: Option<String>,
}

async fn track_waveform(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<WaveformQuery>,
) -> Response {
    let assets = state.assets.borrow().clone();
    serve_waveform(
        &id,
        q,
        assets.waveform.clone(),
        assets.waveform_key.clone(),
        "no waveform yet: it is made the first time the track is loaded",
    )
    .await
}

async fn track_stem_waveform(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<WaveformQuery>,
) -> Response {
    let assets = state.assets.borrow().clone();
    serve_waveform(
        &id,
        q,
        assets.stem_waveform.clone(),
        assets.stem_waveform_key.clone(),
        "no stem waveforms: the track's stems are not ready",
    )
    .await
}

/// Serves waveform bytes read by `fetch` on the blocking pool; `?v=<key>` is cached for good.
async fn serve_waveform(
    id: &str,
    q: WaveformQuery,
    fetch: Option<crate::Fetch>,
    key: String,
    missing: &'static str,
) -> Response {
    let (Some(track), Some(fetch)) = (parse_track(id), fetch) else {
        return (StatusCode::NOT_FOUND, "no waveform").into_response();
    };
    let bytes = tokio::task::spawn_blocking(move || fetch(track)).await;
    match bytes {
        Ok(Some(b)) => {
            let cache = if q.v.as_deref() == Some(key.as_str()) {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            };
            (
                [
                    (header::CONTENT_TYPE, "application/octet-stream"),
                    (header::CACHE_CONTROL, cache),
                ],
                b,
            )
                .into_response()
        }
        _ => (StatusCode::NOT_FOUND, missing).into_response(),
    }
}

/// What image an artwork's bytes are, by their own signature.
pub fn image_type(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if b.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else {
        None
    }
}

async fn track_art(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let assets = state.assets.borrow().clone();
    let (Some(track), Some(fetch)) = (parse_track(&id), assets.art.clone()) else {
        return (StatusCode::NOT_FOUND, "no artwork").into_response();
    };
    match tokio::task::spawn_blocking(move || fetch(track)).await {
        Ok(Some(b)) => match image_type(&b) {
            Some(kind) => (
                [
                    (header::CONTENT_TYPE, kind),
                    (header::CACHE_CONTROL, "public, max-age=3600"),
                    (
                        header::HeaderName::from_static("x-content-type-options"),
                        "nosniff",
                    ),
                ],
                b,
            )
                .into_response(),
            None => (StatusCode::NOT_FOUND, "no artwork").into_response(),
        },
        _ => (StatusCode::NOT_FOUND, "no artwork").into_response(),
    }
}

async fn set_log(State(state): State<AppState>) -> Response {
    axum::Json(state.set_log.borrow().as_ref().clone()).into_response()
}

async fn transition_detail(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let map = state.transitions.borrow().clone();
    match map.get(&id) {
        Some(d) => axum::Json(d.as_ref().clone()).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            "no such transition: only the running one, the planned ones and the latest finished ones are kept",
        )
            .into_response(),
    }
}

async fn feedback_summary(State(state): State<AppState>) -> Response {
    axum::Json(state.status.borrow().feedback.clone()).into_response()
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
    let view = state.library.borrow().as_ref().clone();
    axum::Json(view).into_response()
}

/// Hands a music action to the control loop and waits for its answer.
async fn send_music(state: &AppState, action: MusicAction) -> Response {
    let (tx, rx) = oneshot::channel();
    if state
        .music
        .try_send(MusicRequest { action, reply: tx })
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

async fn choose_folder(
    State(state): State<AppState>,
    axum::Json(cmd): axum::Json<FolderCommand>,
) -> Response {
    send_music(
        &state,
        MusicAction::Load(std::path::PathBuf::from(cmd.folder)),
    )
    .await
}

/// The body is optional: empty means "from the start".
async fn play(State(state): State<AppState>, body: axum::body::Bytes) -> Response {
    let cmd = if body.iter().all(u8::is_ascii_whitespace) {
        PlayCommand::default()
    } else {
        match serde_json::from_slice::<PlayCommand>(&body) {
            Ok(cmd) => cmd,
            Err(e) => return (StatusCode::BAD_REQUEST, format!("bad body: {e}")).into_response(),
        }
    };
    send_music(&state, MusicAction::Play { resume: cmd.resume }).await
}

async fn stop(State(state): State<AppState>) -> Response {
    send_music(&state, MusicAction::Stop).await
}

/// Opens the folder picker on the engine's machine (it can stay open for minutes, so it runs
/// on the blocking pool), then hands the chosen folder to the control loop.
async fn pick_folder(State(state): State<AppState>) -> Response {
    if state.picking.swap(true, Ordering::AcqRel) {
        return axum::Json(FolderAck::refused(
            None,
            "a folder picker is already open on the engine's Mac",
        ))
        .into_response();
    }
    let picked = tokio::task::spawn_blocking(crate::folder::pick_folder).await;
    state.picking.store(false, Ordering::Release);
    match picked {
        Ok(Ok(Some(folder))) => send_music(&state, MusicAction::Load(folder)).await,
        Ok(Ok(None)) => axum::Json(FolderAck {
            accepted: false,
            folder: None,
            cancelled: true,
            message: "no folder chosen".into(),
        })
        .into_response(),
        Ok(Err(e)) => axum::Json(FolderAck::refused(None, e)).into_response(),
        Err(_) => axum::Json(FolderAck::refused(None, "the folder picker crashed")).into_response(),
    }
}

async fn status(State(state): State<AppState>) -> Response {
    axum::Json(state.status.borrow().clone()).into_response()
}

/// `GET /v1/licence`: where the product licence stands (RL-08); "off" without the check.
async fn licence(State(state): State<AppState>) -> Response {
    let Some(licensing) = state.licensing else {
        return axum::Json(crate::licence::LicenceView::off()).into_response();
    };
    match tokio::task::spawn_blocking(move || licensing.view()).await {
        Ok(view) => axum::Json(view).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the licence check failed",
        )
            .into_response(),
    }
}

/// `POST /v1/licence`: verifies a licence file and stores it when it verifies (RL-08).
async fn add_licence(
    State(state): State<AppState>,
    axum::Json(cmd): axum::Json<crate::licence::LicenceCommand>,
) -> Response {
    let Some(licensing) = state.licensing else {
        return axum::Json(crate::licence::refused(
            "this build does not check a licence: nothing to add",
            crate::licence::LicenceView::off(),
        ))
        .into_response();
    };
    if cmd.text.len() > crate::licence::MAX_LICENCE_BYTES {
        let view = tokio::task::spawn_blocking({
            let licensing = Arc::clone(&licensing);
            move || licensing.view()
        })
        .await
        .unwrap_or_default();
        return axum::Json(crate::licence::refused(
            "this file is too long to be a licence file",
            view,
        ))
        .into_response();
    }
    match tokio::task::spawn_blocking(move || licensing.add(&cmd.text)).await {
        Ok(ack) => axum::Json(ack).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "the licence check failed",
        )
            .into_response(),
    }
}

/// `GET /v1/licenses`: the third-party notices (RL-03), as plain text.
async fn licenses() -> Response {
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
        crate::notices::THIRD_PARTY_NOTICES,
    )
        .into_response()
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
            "dj_output_lufs",
            "Momentary loudness of the output, LUFS.",
            f64::from(m.output_lufs),
        ),
        (
            "dj_output_peak_dbfs",
            "Sample peak of the output's last 100 ms.",
            f64::from(m.output_peak_db),
        ),
        (
            "dj_heard_seconds",
            "Output time leaving for the device.",
            v.heard_s,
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

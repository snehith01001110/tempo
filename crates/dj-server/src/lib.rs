//! Session state, command log, persistence and (from M5) the HTTP/WebSocket API.
//!
//! Never on the audio path.

pub mod api;
pub mod session;

pub use api::{
    ApiCommand, ApiKind, ApiRequest, ApiServer, ControlLink, MetricsView, StatusView, TrackView,
    TransitionView, serve,
};
pub use session::{Ack, Command, CommandKind, LogEntry, Session, SessionStatus, Snapshot};

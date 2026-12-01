//! Session state, command log, persistence and (from M5) the HTTP/WebSocket API.
//!
//! Never on the audio path.

pub mod api;
#[cfg(test)]
mod golden;
pub mod schema;
pub mod session;

pub use api::{
    ApiCommand, ApiKind, ApiRequest, ApiServer, ControlLink, MetricsView, StatusView, TrackView,
    TransitionView, serve,
};
pub use schema::api_schema;
pub use session::{Ack, Command, CommandKind, LogEntry, Session, SessionStatus, Snapshot};

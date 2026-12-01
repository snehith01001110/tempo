//! Session state, command log, persistence and (from M5) the HTTP/WebSocket API.
//!
//! Never on the audio path.

pub mod session;

pub use session::{Ack, Command, CommandKind, LogEntry, Session, SessionStatus, Snapshot};

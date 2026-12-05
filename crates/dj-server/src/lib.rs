//! Session state, command log, persistence and (from M5) the HTTP/WebSocket API.
//!
//! Never on the audio path.

pub mod api;
pub mod assets;
pub mod auth;
pub mod detail;
pub mod feedback;
pub mod folder;
#[cfg(test)]
mod golden;
mod guard;
pub mod library;
pub mod licence;
pub mod notices;
pub mod record;
pub mod schema;
pub mod session;
pub mod signals;
pub mod transition_detail;
pub mod ui;

pub use api::{
    ApiCommand, ApiKind, ApiOptions, ApiRequest, ApiServer, ControlLink, HEARTBEAT, MetricsView,
    PendingSkipView, PlayingView, RequestView, STATUS_STEP_S, StatusView, TrackView,
    TransitionView, serve, status_sample,
};
pub use assets::{DetailFetch, Fetch, TrackAssets};
pub use detail::{
    DetailParts, TrackDetailView, VocalSource, VocalsView, WaveformInfo, track_detail,
};
pub use feedback::{
    FeedbackCommand, FeedbackCounts, FeedbackLine, FeedbackRequest, Rateable, Rater, RaterKind,
    RatingView, Ratings, Reason, Verdict, rateable,
};
pub use folder::{
    FolderAck, FolderCommand, LibraryState, LibraryStatus, MusicAction, MusicRequest, PlayCommand,
    StemsView, WorkView, pick_folder,
};
pub use library::{KeyNotation, LibraryTrack, LibraryView, library_tracks};
pub use licence::{LicenceAck, LicenceCommand, LicenceState, LicenceView, Licensing};
pub use record::{Cause, RecordContext, TransitionRecord};
pub use schema::api_schema;
pub use session::{
    Ack, Command, CommandKind, LogEntry, Session, SessionStatus, Snapshot, StyleValue,
};
pub use signals::{SignalKind, SignalLine, signal, signal_for_command};
pub use transition_detail::{MeasuredView, SetLogEntry, SetLogView, TransitionDetailView};
pub use ui::UiFiles;

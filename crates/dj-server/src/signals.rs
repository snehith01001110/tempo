//! Signals nobody has to tap (ADR 0027, FB-04): skips, requests, stops and steering, appended
//! to `signals.jsonl` with what was playing and which transition came last. A weaker signal
//! than a rating: a skip may be about the song, not the transition.

use serde::{Deserialize, Serialize};

use crate::record::transition_id;
use crate::session::{CommandKind, LogEntry, Session};

/// File in the state directory that holds the signals, one JSON object a line.
pub const SIGNALS_FILE: &str = "signals.jsonl";
/// A skip this soon after a transition ends may be about the transition (seconds).
pub const SOON_AFTER_TRANSITION_S: f64 = 30.0;

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// Skip pressed with no transition running.
    Skip,
    /// Skip pressed again: sooner.
    Sooner,
    /// Skip pressed while a transition ran: it was shortened.
    SkipDuringTransition,
    /// `play_next`.
    PlayNext,
    /// `play_soon`.
    PlaySoon,
    /// The host took a song from the shortlist.
    Take,
    /// The host vetoed a song.
    Veto,
    /// The host asked for another technique.
    Technique,
    /// The music was stopped.
    Stop,
    /// Other music was chosen while a set played.
    FolderChanged,
    /// Measuring played transitions stopped for the set (an underrun while measuring).
    MeasuringStopped,
}

/// One line of `signals.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignalLine {
    /// Always `"signal"`.
    pub kind: String,
    /// What happened.
    pub signal: SignalKind,
    /// Wall-clock time, milliseconds since the Unix epoch.
    pub at_unix_ms: u64,
    /// Output time, seconds.
    pub at_s: f64,
    /// The transition that finished last (`null` before the first).
    pub last_transition: Option<String>,
    /// The track heard.
    pub track: String,
    /// Where in it, as a share of its length (`null` when unknown).
    pub track_share: Option<f64>,
    /// For a skip: the transition it causes.
    pub causes: Option<String>,
    /// The track asked for, taken, or vetoed.
    pub target: Option<String>,
    /// The technique asked for.
    pub template: Option<String>,
    /// What the DJ's own pick was (take, veto).
    pub dj_pick: Option<String>,
    /// Where the taken song ranked in the shortlist (take).
    pub rank: Option<u32>,
    /// A skip within [`SOON_AFTER_TRANSITION_S`] of a transition's end: it may be about the
    /// transition or about the song.
    pub soon_after_transition: bool,
    /// Whether the engine accepted it.
    pub accepted: bool,
}

/// A signal at output sample `now`, without the command-specific fields.
pub fn signal(
    session: &Session,
    session_id: &str,
    now: u64,
    sample_rate_hz: u32,
    kind: SignalKind,
    at_unix_ms: u64,
) -> SignalLine {
    let sr = f64::from(sample_rate_hz);
    let now_s = now as f64 / sr;
    let st = session.status(now);
    let transitions = &session.compiled().transitions;
    let last = (0..session.transitions_started(now))
        .rev()
        .find(|&i| transitions[i].end_s <= now_s);
    let duration = session
        .planner()
        .track(st.current)
        .map(|t| t.duration_s)
        .filter(|d| *d > 0.0);
    let soon = matches!(
        kind,
        SignalKind::Skip | SignalKind::Sooner | SignalKind::SkipDuringTransition
    ) && last.is_some_and(|i| now_s - transitions[i].end_s <= SOON_AFTER_TRANSITION_S);
    SignalLine {
        kind: "signal".into(),
        signal: kind,
        at_unix_ms,
        at_s: now_s,
        last_transition: last.map(|i| transition_id(session_id, session.transition_number(i))),
        track: st.current.to_string(),
        track_share: st.position_s.zip(duration).map(|(p, d)| p / d),
        causes: None,
        target: None,
        template: None,
        dj_pick: None,
        rank: None,
        soon_after_transition: soon,
        accepted: true,
    }
}

/// The signal a logged command gives, if any. Call right after the command was handled.
pub fn signal_for_command(
    session: &Session,
    session_id: &str,
    now: u64,
    sample_rate_hz: u32,
    entry: &LogEntry,
    at_unix_ms: u64,
) -> Option<SignalLine> {
    let (kind, target) = match &entry.command.kind {
        CommandKind::Skip => {
            let m = &entry.ack.message;
            let kind = if m.starts_with("transition") {
                SignalKind::SkipDuringTransition
            } else if m.starts_with("sooner") || m.contains("already sooner") {
                SignalKind::Sooner
            } else {
                SignalKind::Skip
            };
            (kind, None)
        }
        CommandKind::PlayNext(t) => (SignalKind::PlayNext, Some(t.to_string())),
        CommandKind::PlaySoon { track, .. } => (SignalKind::PlaySoon, Some(track.to_string())),
        CommandKind::Take(t) => (SignalKind::Take, Some(t.to_string())),
        CommandKind::Veto(t) => (SignalKind::Veto, t.map(|t| t.to_string())),
        CommandKind::Technique(_) => (SignalKind::Technique, None),
        CommandKind::Status
        | CommandKind::StemsReady(_)
        | CommandKind::StemsGone(_)
        | CommandKind::MashupFits(_)
        | CommandKind::Auditioned(_)
        | CommandKind::Style(_)
        | CommandKind::Library { .. } => return None,
    };
    let mut line = signal(session, session_id, now, sample_rate_hz, kind, at_unix_ms);
    line.target = target;
    line.accepted = entry.ack.accepted;
    if let CommandKind::Technique(t) = &entry.command.kind {
        line.template = serde_json::to_value(t)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned));
    }
    if matches!(kind, SignalKind::Take | SignalKind::Veto)
        && let Some((pick, rank)) = session.last_steer()
    {
        line.dj_pick = Some(pick.to_string());
        line.rank = rank.map(|r| r as u32);
        if kind == SignalKind::Veto && line.target.is_none() {
            line.target = line.dj_pick.clone();
        }
    }
    if matches!(kind, SignalKind::Skip | SignalKind::Sooner) {
        line.causes = session
            .pending_skip_index()
            .map(|i| transition_id(session_id, session.transition_number(i)));
    }
    Some(line)
}

//! Ratings of transitions (ADR 0027): `POST /v1/feedback`, checked against what can be rated
//! now, kept for the status and appended to `feedback.jsonl`.

use std::collections::HashMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use dj_core::config::FeedbackConfig;
pub use dj_core::feedback::{Reason, Verdict};

use crate::session::{Ack, Session};

/// File in the state directory that holds the ratings, one JSON object a line.
pub const FEEDBACK_FILE: &str = "feedback.jsonl";
/// The longest note a rating may carry, in characters.
pub const MAX_NOTE_CHARS: usize = 280;

/// Who rates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RaterKind {
    /// The host, from the console.
    #[default]
    Host,
    /// A guest (not enabled yet: needs authentication first).
    Guest,
}

/// Who rates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rater {
    /// Host or guest. Guest ratings will be kept apart from the host's.
    pub kind: RaterKind,
}

/// A rating as it arrives over HTTP.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedbackCommand {
    /// The transition's id (from the status).
    pub transition: String,
    /// Thumbs up or down.
    pub verdict: Verdict,
    /// Optional reasons; each must belong to the verdict.
    #[serde(default)]
    pub reasons: Vec<Reason>,
    /// Optional free text, at most 280 characters; stored as given.
    #[serde(default)]
    pub note: Option<String>,
    /// Who rates (default: the host).
    #[serde(default)]
    pub rater: Rater,
    /// Caller-chosen id, echoed in the acknowledgement.
    #[serde(default)]
    pub request_id: String,
    /// Who sends it (recorded).
    #[serde(default)]
    pub caller: Option<String>,
}

/// A rating handed to the control loop, with where to send the acknowledgement.
#[derive(Debug)]
pub struct FeedbackRequest {
    /// The rating.
    pub command: FeedbackCommand,
    /// Reply channel; dropping it answers 503.
    pub reply: oneshot::Sender<Ack>,
}

/// A rating as the status shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RatingView {
    /// Thumbs up or down.
    pub verdict: Verdict,
    /// Reasons given.
    pub reasons: Vec<Reason>,
}

/// How many transitions were played and rated (FB-08).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeedbackCounts {
    /// Transitions played in this set.
    pub set_played: u32,
    /// Of those, rated by the host.
    pub set_rated: u32,
    /// Rated up.
    pub set_up: u32,
    /// Rated down.
    pub set_down: u32,
    /// Transitions played in every set recorded in the state directory.
    pub all_played: u32,
    /// Of those, rated by the host.
    pub all_rated: u32,
    /// Rated up.
    pub all_up: u32,
    /// Rated down.
    pub all_down: u32,
}

impl FeedbackCounts {
    /// Counts in the state directory `dir` (before this set): records and the host's latest
    /// rating of each.
    pub fn read(dir: &std::path::Path) -> Self {
        let mut c = Self::default();
        if let Ok(text) = std::fs::read_to_string(dir.join(crate::record::TRANSITIONS_FILE)) {
            c.all_played = text
                .lines()
                .filter(|l| l.contains("\"kind\":\"transition\""))
                .count() as u32;
        }
        if let Ok(text) = std::fs::read_to_string(dir.join(FEEDBACK_FILE)) {
            let mut latest: HashMap<String, Verdict> = HashMap::new();
            for line in text.lines() {
                if let Ok(f) = serde_json::from_str::<FeedbackLine>(line)
                    && f.rater.kind == RaterKind::Host
                {
                    latest.insert(f.transition, f.verdict);
                }
            }
            c.all_rated = latest.len() as u32;
            c.all_up = latest.values().filter(|v| **v == Verdict::Up).count() as u32;
            c.all_down = c.all_rated - c.all_up;
        }
        c
    }

    /// These counts for a set that has played `played` transitions with `ratings`, on top of
    /// `before` (the state directory before the set).
    pub fn with_set(before: &Self, played: u32, ratings: &Ratings) -> Self {
        let up = ratings
            .by_transition
            .values()
            .filter(|r| r.verdict == Verdict::Up)
            .count() as u32;
        let rated = ratings.by_transition.len() as u32;
        Self {
            set_played: played,
            set_rated: rated,
            set_up: up,
            set_down: rated - up,
            all_played: before.all_played + played,
            all_rated: before.all_rated + rated,
            all_up: before.all_up + up,
            all_down: before.all_down + rated - up,
        }
    }
}

/// One line of `feedback.jsonl`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FeedbackLine {
    /// Always `"rating"`.
    pub kind: String,
    /// Wall-clock time, milliseconds since the Unix epoch (UTC).
    pub at_unix_ms: u64,
    /// The transition rated.
    pub transition: String,
    /// Its recipe when rated.
    pub recipe: String,
    /// Thumbs up or down.
    pub verdict: Verdict,
    /// Reasons.
    pub reasons: Vec<Reason>,
    /// Free text, as given.
    pub note: Option<String>,
    /// Who rated.
    pub rater: Rater,
    /// Who sent it.
    pub caller: Option<String>,
    /// Output time of the rating, seconds.
    pub at_s: f64,
}

/// A transition that can be rated now.
#[derive(Clone, Debug, PartialEq)]
pub struct Rateable {
    /// Its id.
    pub id: String,
    /// Its recipe.
    pub recipe: String,
    /// Output time after which it can no longer be rated, seconds.
    pub until_s: f64,
}

/// The transitions that can be rated at output sample `now`: the running one and the latest
/// `cfg.rateable` finished ones, each until `cfg.window_s` after it ends.
pub fn rateable(
    session: &Session,
    session_id: &str,
    now: u64,
    sample_rate_hz: u32,
    cfg: &FeedbackConfig,
) -> Vec<Rateable> {
    let now_s = now as f64 / f64::from(sample_rate_hz);
    let started = session.transitions_started(now);
    let transitions = &session.compiled().transitions;
    let mut out = Vec::new();
    let mut finished = 0;
    for i in (0..started).rev() {
        let t = &transitions[i];
        let until_s = t.end_s + cfg.window_s;
        if t.end_s > now_s {
            // Running.
        } else {
            if finished >= cfg.rateable as usize {
                break;
            }
            finished += 1;
            if until_s < now_s {
                continue;
            }
        }
        out.push(Rateable {
            id: crate::record::transition_id(session_id, session.transition_number(i)),
            recipe: session
                .plan()
                .steps
                .get(i)
                .map(|s| crate::record::recipe(&s.transition))
                .unwrap_or_default(),
            until_s,
        });
    }
    out
}

/// The ratings of the set now playing.
#[derive(Debug, Default)]
pub struct Ratings {
    by_transition: HashMap<String, RatingView>,
}

impl Ratings {
    /// No ratings.
    pub fn new() -> Self {
        Self::default()
    }

    /// The host's latest rating of a transition.
    pub fn get(&self, transition: &str) -> Option<&RatingView> {
        self.by_transition.get(transition)
    }

    /// Checks `cmd` against what can be rated now and keeps it. Returns the line to append to
    /// `feedback.jsonl`, or why it was refused.
    pub fn rate(
        &mut self,
        cmd: &FeedbackCommand,
        rateable: &[Rateable],
        now_s: f64,
        at_unix_ms: u64,
    ) -> Result<FeedbackLine, String> {
        if cmd.rater.kind == RaterKind::Guest {
            return Err("guest ratings are not enabled".into());
        }
        if let Some(r) = cmd.reasons.iter().find(|r| r.verdict() != cmd.verdict) {
            let name = serde_json::to_value(r)
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            return Err(format!("reason {name} does not explain that verdict"));
        }
        if let Some(note) = &cmd.note
            && note.chars().count() > MAX_NOTE_CHARS
        {
            return Err(format!(
                "the note is longer than {MAX_NOTE_CHARS} characters"
            ));
        }
        let Some(target) = rateable.iter().find(|r| r.id == cmd.transition) else {
            return Err(if cmd.transition.contains(':') {
                "too late to rate, or no such transition".into()
            } else {
                "no such transition".into()
            });
        };
        let mut reasons = Vec::new();
        for r in &cmd.reasons {
            if !reasons.contains(r) {
                reasons.push(*r);
            }
        }
        self.by_transition.insert(
            target.id.clone(),
            RatingView {
                verdict: cmd.verdict,
                reasons: reasons.clone(),
            },
        );
        Ok(FeedbackLine {
            kind: "rating".into(),
            at_unix_ms,
            transition: target.id.clone(),
            recipe: target.recipe.clone(),
            verdict: cmd.verdict,
            reasons,
            note: cmd.note.clone(),
            rater: cmd.rater.clone(),
            caller: cmd.caller.clone(),
            at_s: now_s,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(transition: &str, verdict: Verdict, reasons: &[Reason]) -> FeedbackCommand {
        FeedbackCommand {
            transition: transition.into(),
            verdict,
            reasons: reasons.to_vec(),
            note: None,
            rater: Rater::default(),
            request_id: "r".into(),
            caller: None,
        }
    }

    fn open() -> Vec<Rateable> {
        vec![Rateable {
            id: "s:3".into(),
            recipe: "abc".into(),
            until_s: 500.0,
        }]
    }

    #[test]
    fn a_rating_is_kept_and_a_second_replaces_it() {
        let mut r = Ratings::new();
        let line = r
            .rate(
                &cmd("s:3", Verdict::Down, &[Reason::OffBeat]),
                &open(),
                10.0,
                1,
            )
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(line.recipe, "abc");
        assert_eq!(r.get("s:3").map(|v| v.verdict), Some(Verdict::Down));
        r.rate(
            &cmd("s:3", Verdict::Up, &[Reason::Smooth]),
            &open(),
            11.0,
            2,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(r.get("s:3").map(|v| v.verdict), Some(Verdict::Up));
    }

    #[test]
    fn refusals_say_why() {
        let mut r = Ratings::new();
        let late = r.rate(&cmd("s:1", Verdict::Up, &[]), &open(), 10.0, 1);
        assert!(late.is_err_and(|e| e.contains("too late")));
        let wrong = r.rate(
            &cmd("s:3", Verdict::Up, &[Reason::OffBeat]),
            &open(),
            10.0,
            1,
        );
        assert!(wrong.is_err_and(|e| e.contains("off_beat")));
        let mut long = cmd("s:3", Verdict::Up, &[]);
        long.note = Some("x".repeat(281));
        assert!(r.rate(&long, &open(), 10.0, 1).is_err());
        let mut guest = cmd("s:3", Verdict::Up, &[]);
        guest.rater.kind = RaterKind::Guest;
        assert!(
            r.rate(&guest, &open(), 10.0, 1)
                .is_err_and(|e| e.contains("guest"))
        );
        assert!(r.get("s:3").is_none());
    }
}

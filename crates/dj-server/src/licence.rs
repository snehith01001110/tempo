//! The product licence as the API shows it (RL-08, ADR 0040): whether this build checks one,
//! where the state directory stands (licensed, in the trial, trial over), and adding a licence
//! file.
//!
//! The server knows nothing of the licence format: the `dj` binary hands it a [`Licensing`]
//! when it is built with the check (`licence-check`), and nothing otherwise. Without one,
//! `GET /v1/licence` answers [`LicenceView::off`] and `POST /v1/licence` is refused, so a
//! build without the check shows nothing about licences.
//!
//! - `GET /v1/licence`: the [`LicenceView`].
//! - `POST /v1/licence`: a [`LicenceCommand`] (the file's text) in, a [`LicenceAck`] out. A
//!   licence is stored only when it verifies; one that does not leaves what was there.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The longest licence file accepted, in bytes (a real one is under 1 KB).
pub const MAX_LICENCE_BYTES: usize = 16 * 1024;

/// Where the licence stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LicenceState {
    /// This build does not check a licence: everything is unlocked.
    #[default]
    Off,
    /// A valid licence is in the state directory.
    Licensed,
    /// No valid licence; the trial is running.
    Trial,
    /// No valid licence and the trial is over: the set playing finishes, a new one does not
    /// start. Nothing is deleted.
    Ended,
}

/// `GET /v1/licence`: the licence as the engine sees it now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LicenceView {
    /// Whether this build checks a licence at all. `false`: show nothing about licences.
    pub checked: bool,
    /// Where it stands.
    pub state: LicenceState,
    /// Who the licence is for (`licensed` only).
    pub licensee: Option<String>,
    /// The licence's id (`licensed` only).
    pub id: Option<String>,
    /// The major version it covers (`licensed` only).
    pub major: Option<u32>,
    /// Its last valid day, `YYYY-MM-DD`, if it expires (`licensed` only).
    pub expires: Option<String>,
    /// Whole days of the trial left, rounded up (`trial` only).
    pub trial_days_left: Option<u32>,
    /// Why the licence file in the state directory, if there is one, was not accepted.
    pub problem: Option<String>,
}

impl LicenceView {
    /// What a build without the check answers.
    pub fn off() -> Self {
        Self::default()
    }
}

/// `POST /v1/licence`: add this licence file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LicenceCommand {
    /// The licence file's whole text.
    pub text: String,
}

/// The answer to adding a licence file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LicenceAck {
    /// Whether the licence verified and is now stored.
    pub accepted: bool,
    /// Human-readable detail: who it is for, or why it was not accepted.
    pub message: String,
    /// The licence as it stands after this.
    pub licence: LicenceView,
}

/// The licence check of a build that has one (the `dj` binary's `licence-check` feature).
/// Called on the API's blocking pool: it may read and write the state directory.
pub trait Licensing: Send + Sync + std::fmt::Debug {
    /// Where the licence stands now (this may start the trial on the first call).
    fn view(&self) -> LicenceView;
    /// Verifies `text` as a licence file and stores it when it verifies.
    fn add(&self, text: &str) -> LicenceAck;
}

/// The answer of a build without the check, or to a file too long to be a licence.
pub(crate) fn refused(message: &str, licence: LicenceView) -> LicenceAck {
    LicenceAck {
        accepted: false,
        message: message.to_owned(),
        licence,
    }
}

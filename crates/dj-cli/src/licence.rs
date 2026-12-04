//! The licence check (RL-08, ADR 0040), built and switched off: the `licence-check` feature
//! compiles it in, and no build enables it by default. Without the feature this module is a
//! gate that always opens and hands the API no licence check: the app is fully unlocked and
//! says nothing about licences.

use std::path::Path;
use std::sync::Arc;

/// Whether a new set may start; the set already playing always finishes. With the check built
/// in: while the trial lasts, or with a valid licence in the state directory. Without it:
/// always.
#[cfg(not(feature = "licence-check"))]
pub(crate) fn may_start_set(_state_dir: &Path) -> Result<(), String> {
    Ok(())
}

/// The licence check the API shows and takes licence files through: none in this build.
#[cfg(not(feature = "licence-check"))]
pub(crate) fn licensing(_state_dir: &Path) -> Option<Arc<dyn dj_server::Licensing>> {
    None
}

/// Whether a new set may start; the set already playing always finishes. With the check built
/// in: while the trial lasts, or with a valid licence in the state directory. Without it:
/// always.
#[cfg(feature = "licence-check")]
pub(crate) fn may_start_set(state_dir: &Path) -> Result<(), String> {
    let verifier = dj_licence::Verifier::embedded();
    match dj_licence::access(state_dir, &verifier, dj_licence::TRIAL_DAYS, now_s()) {
        dj_licence::Access::Ended { licence } => Err(match licence {
            Some(why) => format!(
                "the trial has ended and the licence file was not accepted ({why}): \
                 nothing is deleted, and a new set starts once a valid licence is added"
            ),
            None => "the trial has ended: nothing is deleted, and a new set starts once a \
                     licence file is added"
                .to_owned(),
        }),
        _ => Ok(()),
    }
}

/// The licence check the API shows and takes licence files through, on `state_dir`.
#[cfg(feature = "licence-check")]
pub(crate) fn licensing(state_dir: &Path) -> Option<Arc<dyn dj_server::Licensing>> {
    Some(Arc::new(FileLicensing::new(
        state_dir,
        dj_licence::Verifier::embedded(),
    )))
}

#[cfg(feature = "licence-check")]
fn now_s() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The licence file in the state directory, checked by a verifier (the build's embedded keys;
/// tests give their own).
#[cfg(feature = "licence-check")]
#[derive(Debug)]
pub(crate) struct FileLicensing {
    dir: std::path::PathBuf,
    verifier: dj_licence::Verifier,
    /// Seconds since 1970, fixed in tests; the clock otherwise.
    now_s: Option<u64>,
}

#[cfg(feature = "licence-check")]
impl FileLicensing {
    pub(crate) fn new(dir: &Path, verifier: dj_licence::Verifier) -> Self {
        Self {
            dir: dir.to_path_buf(),
            verifier,
            now_s: None,
        }
    }

    fn now(&self) -> u64 {
        self.now_s.unwrap_or_else(now_s)
    }

    /// Writes the file beside its place, then moves it there: a licence is never half
    /// written.
    fn store(&self, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{}.new", dj_licence::LICENCE_FILE));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, self.dir.join(dj_licence::LICENCE_FILE))
    }
}

#[cfg(feature = "licence-check")]
impl dj_server::Licensing for FileLicensing {
    fn view(&self) -> dj_server::LicenceView {
        use dj_server::{LicenceState, LicenceView};
        let access = dj_licence::access(
            &self.dir,
            &self.verifier,
            dj_licence::TRIAL_DAYS,
            self.now(),
        );
        let base = LicenceView {
            checked: true,
            ..LicenceView::default()
        };
        match access {
            dj_licence::Access::Licensed(l) => LicenceView {
                state: LicenceState::Licensed,
                licensee: Some(l.licensee),
                id: Some(l.id),
                major: Some(l.major),
                expires: l.expires.map(|d| d.to_string()),
                ..base
            },
            dj_licence::Access::Trial { left_s, licence } => LicenceView {
                state: LicenceState::Trial,
                trial_days_left: Some(u32::try_from(left_s.div_ceil(86_400)).unwrap_or(u32::MAX)),
                problem: licence,
                ..base
            },
            dj_licence::Access::Ended { licence } => LicenceView {
                state: LicenceState::Ended,
                problem: licence,
                ..base
            },
        }
    }

    fn add(&self, text: &str) -> dj_server::LicenceAck {
        let today = dj_licence::Day::from_unix_s(self.now());
        let (accepted, message) = match self.verifier.verify(text, today) {
            Ok(l) => match self.store(text) {
                Ok(()) => (true, format!("licensed to {}", l.licensee)),
                Err(e) => (
                    false,
                    format!("the licence is valid but could not be stored: {e}"),
                ),
            },
            Err(e) => (
                false,
                format!("the licence file was not accepted: {e}; nothing was changed"),
            ),
        };
        dj_server::LicenceAck {
            accepted,
            message,
            licence: self.view(),
        }
    }
}

#[cfg(all(test, feature = "licence-check"))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use dj_server::{LicenceState, Licensing};
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    /// 2026-12-03, noon.
    const NOW: u64 = 1_796_256_000 + 43_200;

    /// A TEST-ONLY signing key from a fixed seed, worthless outside these tests.
    fn test_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn major() -> u32 {
        env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap()
    }

    fn licence(id: &str) -> dj_licence::Licence {
        dj_licence::Licence {
            product: dj_core::PRODUCT_NAME.into(),
            licensee: "Test Buyer <buyer@example.com>".into(),
            major: major(),
            issued: dj_licence::Day::parse("2026-12-01").unwrap(),
            expires: None,
            id: id.into(),
        }
    }

    fn signed(l: &dj_licence::Licence, key: &SigningKey) -> String {
        l.to_file(&key.sign(&l.signed_bytes()).to_bytes())
    }

    fn checker(dir: &Path, key: &SigningKey, now_s: u64) -> FileLicensing {
        let verifier = dj_licence::Verifier::new(
            &[key.verifying_key().to_bytes()],
            &[],
            dj_core::PRODUCT_NAME,
            major(),
        );
        FileLicensing {
            now_s: Some(now_s),
            ..FileLicensing::new(dir, verifier)
        }
    }

    #[test]
    fn a_new_set_starts_in_the_trial_and_not_after_it() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(may_start_set(dir.path()), Ok(()));
        // The trial started at the first call; move its start back past its length.
        let path = dir.path().join(dj_licence::TRIAL_FILE);
        let mut t: dj_licence::Trial =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        t.first_run_s -= u64::from(dj_licence::TRIAL_DAYS) * 86_400 + 1;
        std::fs::write(&path, serde_json::to_string(&t).unwrap()).unwrap();
        let why = may_start_set(dir.path()).unwrap_err();
        assert!(why.contains("trial has ended"), "{why}");
    }

    #[test]
    fn the_trial_shows_its_days_then_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let key = test_key(7);
        let days = dj_licence::TRIAL_DAYS;
        let v = checker(dir.path(), &key, NOW).view();
        assert!(v.checked);
        assert_eq!(v.state, LicenceState::Trial);
        assert_eq!(v.trial_days_left, Some(days));
        assert_eq!(v.problem, None);
        // Half a day in: still all the days, rounded up; a day and a second in: one fewer.
        let at = |s: u64| checker(dir.path(), &key, NOW + s).view();
        assert_eq!(at(43_200).trial_days_left, Some(days));
        assert_eq!(at(86_401).trial_days_left, Some(days - 1));
        let ended = at(u64::from(days) * 86_400);
        assert_eq!(ended.state, LicenceState::Ended);
        assert_eq!(ended.trial_days_left, None);
    }

    #[test]
    fn a_good_licence_is_stored_and_a_bad_one_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let key = test_key(7);
        let c = checker(dir.path(), &key, NOW);
        let stored = dir.path().join(dj_licence::LICENCE_FILE);

        // Signed by another key: refused, nothing written, the trial goes on.
        let ack = c.add(&signed(&licence("ORDER-1"), &test_key(8)));
        assert!(!ack.accepted);
        assert!(ack.message.contains("signature"), "{}", ack.message);
        assert!(!stored.exists());
        assert_eq!(ack.licence.state, LicenceState::Trial);
        // Not a licence at all.
        let ack = c.add("hello");
        assert!(!ack.accepted && ack.message.contains("not a licence file"));

        // A good one: stored, and the view names it.
        let good = signed(&licence("ORDER-1"), &key);
        let ack = c.add(&good);
        assert!(ack.accepted, "{}", ack.message);
        assert!(ack.message.contains("Test Buyer"), "{}", ack.message);
        assert_eq!(std::fs::read_to_string(&stored).unwrap(), good);
        assert_eq!(ack.licence.state, LicenceState::Licensed);
        assert_eq!(ack.licence.id.as_deref(), Some("ORDER-1"));
        assert_eq!(ack.licence.trial_days_left, None);

        // A tampered one afterwards: refused, and the good one stays.
        let tampered = good.replace("ORDER-1", "ORDER-2");
        let ack = c.add(&tampered);
        assert!(!ack.accepted);
        assert_eq!(std::fs::read_to_string(&stored).unwrap(), good);
        assert_eq!(ack.licence.state, LicenceState::Licensed);

        // Long after the trial, the stored licence still counts.
        let later = checker(dir.path(), &key, NOW + 100 * 86_400);
        assert_eq!(later.view().state, LicenceState::Licensed);
    }

    #[test]
    fn the_builds_own_keys_verify_nothing_and_say_so() {
        let dir = tempfile::tempdir().unwrap();
        let c = licensing(dir.path()).unwrap();
        let ack = c.add(&signed(&licence("ORDER-1"), &test_key(7)));
        assert!(!ack.accepted);
        assert!(
            ack.message.contains("no licence keys"),
            "the placeholders: {}",
            ack.message
        );
        assert!(!dir.path().join(dj_licence::LICENCE_FILE).exists());
        assert_eq!(ack.licence.state, LicenceState::Trial);
    }
}

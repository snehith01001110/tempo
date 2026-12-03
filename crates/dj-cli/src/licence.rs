//! The licence check (RL-08, ADR 0040), built and switched off: the `licence-check` feature
//! compiles it in, and no build enables it by default. Without the feature this module is a
//! gate that always opens: the app is fully unlocked and says nothing about licences.

use std::path::Path;

/// Whether a new set may start; the set already playing always finishes. With the check built
/// in: while the trial lasts, or with a valid licence in the state directory. Without it:
/// always.
#[cfg(not(feature = "licence-check"))]
pub(crate) fn may_start_set(_state_dir: &Path) -> Result<(), String> {
    Ok(())
}

/// Whether a new set may start; the set already playing always finishes. With the check built
/// in: while the trial lasts, or with a valid licence in the state directory. Without it:
/// always.
#[cfg(feature = "licence-check")]
pub(crate) fn may_start_set(state_dir: &Path) -> Result<(), String> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let verifier = dj_licence::Verifier::embedded();
    match dj_licence::access(state_dir, &verifier, dj_licence::TRIAL_DAYS, now) {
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

#[cfg(all(test, feature = "licence-check"))]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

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
}

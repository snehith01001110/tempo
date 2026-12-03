//! The licence file and the trial (RL-08). Every key here is made inside the test from a fixed
//! seed: TEST-ONLY keys, worthless outside these tests.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dj_licence::{Access, Day, Licence, LicenceError, Trial, Verifier, access, trial};
use ed25519_dalek::{Signer, SigningKey};

/// A TEST-ONLY signing key from a fixed seed.
fn test_key(seed: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed; 32])
}

fn licence() -> Licence {
    Licence {
        product: "dj".into(),
        licensee: "Test Buyer <buyer@example.com>".into(),
        major: 1,
        issued: Day::parse("2026-12-03").unwrap(),
        expires: None,
        id: "TEST-0001".into(),
    }
}

fn signed(l: &Licence, key: &SigningKey) -> String {
    l.to_file(&key.sign(&l.signed_bytes()).to_bytes())
}

fn verifier(keys: &[&SigningKey], revoked: &[&str]) -> Verifier {
    let keys: Vec<[u8; 32]> = keys.iter().map(|k| k.verifying_key().to_bytes()).collect();
    Verifier::new(&keys, revoked, "dj", 1)
}

fn today() -> Day {
    Day::parse("2027-01-01").unwrap()
}

#[test]
fn a_good_licence_passes_with_either_key() {
    let (current, spare) = (test_key(1), test_key(2));
    let v = verifier(&[&current, &spare], &[]);
    let l = licence();
    assert_eq!(v.verify(&signed(&l, &current), today()), Ok(l.clone()));
    assert_eq!(v.verify(&signed(&l, &spare), today()), Ok(l.clone()));
    // Line endings, surrounding blank lines and spacing do not matter.
    let file = signed(&l, &current)
        .replace('\n', "\r\n")
        .replace(": ", ":   ");
    assert_eq!(v.verify(&format!("\n\n{file}\n"), today()), Ok(l));
}

#[test]
fn a_tampered_licence_fails() {
    let key = test_key(1);
    let v = verifier(&[&key], &[]);
    let file = signed(&licence(), &key);
    for (from, to) in [
        ("Test Buyer", "Someone Else"),
        ("major: 1", "major: 2"),
        ("issued: 2026-12-03", "issued: 2026-12-04"),
        ("id: TEST-0001", "id: TEST-0002"),
    ] {
        let changed = file.replace(from, to);
        assert_ne!(changed, file);
        let err = v.verify(&changed, today()).unwrap_err();
        assert_eq!(err, LicenceError::Signature, "{from}");
    }
    // An expiry added after signing.
    let added = file.replace("id: ", "expires: 2099-01-01\nid: ");
    assert_eq!(v.verify(&added, today()), Err(LicenceError::Signature));
    // A changed signature.
    let sig_at = file.find("signature: ").unwrap() + "signature: ".len();
    let mut bytes = file.into_bytes();
    bytes[sig_at] = if bytes[sig_at] == b'0' { b'1' } else { b'0' };
    let broken = String::from_utf8(bytes).unwrap();
    assert_eq!(v.verify(&broken, today()), Err(LicenceError::Signature));
}

#[test]
fn an_expired_licence_fails() {
    let key = test_key(1);
    let v = verifier(&[&key], &[]);
    let mut l = licence();
    l.expires = Some(Day::parse("2026-12-31").unwrap());
    let file = signed(&l, &key);
    assert!(
        v.verify(&file, Day::parse("2026-12-31").unwrap()).is_ok(),
        "valid on its last day"
    );
    assert_eq!(
        v.verify(&file, today()),
        Err(LicenceError::Expired(Day::parse("2026-12-31").unwrap()))
    );
}

#[test]
fn a_licence_for_another_product_or_version_fails() {
    let key = test_key(1);
    let v = verifier(&[&key], &[]);
    let mut other = licence();
    other.product = "another-app".into();
    assert_eq!(
        v.verify(&signed(&other, &key), today()),
        Err(LicenceError::Product("another-app".into()))
    );
    let mut old = licence();
    old.major = 2;
    assert_eq!(
        v.verify(&signed(&old, &key), today()),
        Err(LicenceError::Major(2))
    );
}

#[test]
fn a_licence_signed_by_an_unknown_key_fails() {
    let v = verifier(&[&test_key(1), &test_key(2)], &[]);
    assert_eq!(
        v.verify(&signed(&licence(), &test_key(3)), today()),
        Err(LicenceError::Signature)
    );
    // The build's placeholders know no key at all.
    assert_eq!(
        Verifier::embedded().verify(&signed(&licence(), &test_key(1)), today()),
        Err(LicenceError::NoKeys)
    );
}

#[test]
fn the_revocation_list_works() {
    let key = test_key(1);
    let file = signed(&licence(), &key);
    assert!(
        verifier(&[&key], &["TEST-0002"])
            .verify(&file, today())
            .is_ok()
    );
    assert_eq!(
        verifier(&[&key], &["TEST-0001"]).verify(&file, today()),
        Err(LicenceError::Revoked)
    );
}

#[test]
fn files_that_are_not_licences_fail_cleanly() {
    let v = verifier(&[&test_key(1)], &[]);
    for text in [
        "",
        "hello",
        "-----BEGIN DJ LICENCE v1-----\nproduct: dj\n-----END DJ LICENCE-----\n",
        "-----BEGIN DJ LICENCE v1-----\nproduct: dj\nproduct: dj\n",
        "-----BEGIN DJ LICENCE v1-----\ncolour: blue\n",
    ] {
        assert!(
            matches!(v.verify(text, today()), Err(LicenceError::Format(_))),
            "{text:?}"
        );
    }
}

const DAY: u64 = 86_400;

#[test]
fn the_trial_survives_a_clock_set_back() {
    let start = 1_796_256_000;
    let mut t = Trial {
        first_run_s: start,
        last_seen_s: start,
    };
    assert_eq!(t.remaining_s(14, start), 14 * DAY);
    assert_eq!(t.remaining_s(14, start + 10 * DAY), 4 * DAY);
    // The clock goes back a year: no days come back.
    assert_eq!(t.remaining_s(14, start - 365 * DAY), 4 * DAY);
    assert_eq!(t.remaining_s(14, start + DAY), 4 * DAY);
    // Forward again, past the end.
    assert_eq!(t.remaining_s(14, start + 15 * DAY), 0);
    assert_eq!(t.remaining_s(14, start), 0);
}

#[test]
fn the_trial_is_kept_in_the_state_directory() {
    let dir = tempfile::tempdir().unwrap();
    let start = 1_796_256_000;
    assert_eq!(trial(dir.path(), 14, start).unwrap(), 14 * DAY);
    assert_eq!(trial(dir.path(), 14, start + 3 * DAY).unwrap(), 11 * DAY);
    // Set back: still 11 days, and the file remembers the latest time seen.
    assert_eq!(trial(dir.path(), 14, start).unwrap(), 11 * DAY);
    let kept = std::fs::read_to_string(dir.path().join(dj_licence::TRIAL_FILE)).unwrap();
    assert!(kept.contains(&(start + 3 * DAY).to_string()), "{kept}");
}

#[test]
fn access_follows_the_licence_then_the_trial() {
    let dir = tempfile::tempdir().unwrap();
    let key = test_key(1);
    let v = verifier(&[&key], &[]);
    let start = 1_796_256_000;
    assert!(matches!(
        access(dir.path(), &v, 14, start),
        Access::Trial { left_s, licence: None } if left_s == 14 * DAY
    ));
    let ended = access(dir.path(), &v, 14, start + 20 * DAY);
    assert_eq!(ended, Access::Ended { licence: None });
    assert!(!ended.may_start());
    // A bad licence file says why, and does not unlock.
    std::fs::write(
        dir.path().join(dj_licence::LICENCE_FILE),
        signed(&licence(), &test_key(9)),
    )
    .unwrap();
    assert!(matches!(
        access(dir.path(), &v, 14, start + 20 * DAY),
        Access::Ended { licence: Some(why) } if why.contains("signature")
    ));
    // A good one unlocks, whatever the trial says.
    std::fs::write(
        dir.path().join(dj_licence::LICENCE_FILE),
        signed(&licence(), &key),
    )
    .unwrap();
    let now = access(dir.path(), &v, 14, start + 20 * DAY);
    assert!(matches!(now, Access::Licensed(_)) && now.may_start());
}

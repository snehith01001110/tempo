//! What `scripts/app`, `scripts/release` and `scripts/release-check` refuse before they build
//! anything (RL-06, RL-07, RL-08, RL-11): research features and the personal build never go
//! into an app or a release; the licence check is the one feature an app may add, by its own
//! option; a release with the licence check needs real keys. The bundle checks themselves are
//! proven by `scripts/release-check --self-test`, which `scripts/release --dry-run` runs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run(script: &str, args: &[&str]) -> Output {
    Command::new(root().join("scripts").join(script))
        .args(args)
        .env_remove("CARGO_BUILD_FEATURES")
        .output()
        .unwrap()
}

fn said(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn the_app_takes_the_licence_check_by_its_option_and_no_other_feature() {
    for args in [
        &["--features", "licence-check"][..],
        &["--features=licence-check"],
        &["--licence-check", "--research"],
        &["--licence-check", "--features", "research-models"],
        &["--all-features", "--licence-check"],
    ] {
        let o = run("app", args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", said(&o));
        assert!(
            said(&o).contains("features are not chosen by hand"),
            "{args:?}"
        );
    }
    // The personal app checks no licence.
    let o = run("app", &["--personal", "--licence-check"]);
    assert_eq!(o.status.code(), Some(2), "{}", said(&o));
    assert!(said(&o).contains("checks no licence"), "{}", said(&o));
    let help = run("app", &["--help"]);
    assert!(help.status.success());
    assert!(said(&help).contains("--licence-check"), "{}", said(&help));
}

#[test]
fn a_release_is_never_the_personal_build_or_a_research_one() {
    for args in [
        &["--personal"][..],
        &["--dry-run", "--personal"],
        &["--research"],
        &["--dry-run", "--features", "research-models"],
        &["--all-features"],
    ] {
        let o = run("release", args);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", said(&o));
    }
    let o = run("release", &["--ci"]);
    assert_eq!(o.status.code(), Some(1), "{}", said(&o));
    assert!(said(&o).contains("--dry-run"));
    // A dry run checks the release as it ships: the licence check off.
    let o = run("release", &["--dry-run", "--licence-check"]);
    assert_eq!(o.status.code(), Some(1), "{}", said(&o));
}

#[test]
fn a_release_with_the_licence_check_needs_real_keys() {
    let lib = std::fs::read_to_string(root().join("crates/dj-licence/src/lib.rs")).unwrap();
    let placeholders = lib.contains("pub const PUBLIC_KEYS: [&str; 2] = [\"\", \"\"];");
    if !placeholders {
        // The owner's keys are in: the release would build. Nothing to refuse here.
        return;
    }
    let o = run("release", &["--licence-check"]);
    assert_eq!(o.status.code(), Some(1), "{}", said(&o));
    assert!(said(&o).contains("placeholders"), "{}", said(&o));
}

#[test]
fn the_bundle_check_needs_a_bundle() {
    let o = run("release-check", &[]);
    assert_eq!(o.status.code(), Some(2), "{}", said(&o));
    let tmp = tempfile::tempdir().unwrap();
    let o = run("release-check", &[tmp.path().to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}", said(&o));
    assert!(said(&o).contains("not an app bundle"), "{}", said(&o));
}

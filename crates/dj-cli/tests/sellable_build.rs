//! The sellable configuration (the `dj` binary with default features) carries no AAC decoder of
//! its own: AAC is decoded by the operating system (RL-01, ADR 0039).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

/// The resolved dependency features of `dj-cli`, as `cargo tree` prints them.
fn features(extra: &[&str]) -> String {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");
    let out = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--locked",
            "--manifest-path",
            manifest,
            "-p",
            "dj-cli",
            "-e",
            "normal,build,features",
            "--prefix",
            "none",
        ])
        .args(extra)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_sellable_build_has_no_aac_decoder() {
    let tree = features(&[]);
    assert!(tree.contains("symphonia "), "the tree lists symphonia");
    assert!(
        !tree.contains("symphonia-codec-aac") && !tree.contains("symphonia feature \"aac\""),
        "an AAC decoder is compiled in"
    );
    // The check can see one: the feature that adds it is found.
    let with = features(&["--features", "dj-analysis/symphonia-aac"]);
    assert!(with.contains("symphonia-codec-aac"));
}

/// RL-08: the licence check is built and switched off. The default build carries none of it:
/// not in the dependency tree, and nothing of the licence format in the binary.
#[test]
fn the_default_build_has_no_licence_check() {
    let tree = features(&[]);
    assert!(
        !tree.contains("dj-licence"),
        "the licence crate is compiled in"
    );
    assert!(!tree.contains("ed25519"), "signature code is compiled in");
    let with = features(&["--features", "licence-check"]);
    assert!(with.contains("dj-licence"));
    // The binary these tests run, when built with default features.
    if cfg!(feature = "licence-check") {
        return;
    }
    let binary = std::fs::read(env!("CARGO_BIN_EXE_dj")).unwrap();
    let marker = b"BEGIN DJ LICENCE";
    assert!(
        !binary.windows(marker.len()).any(|w| w == marker),
        "the dj binary contains the licence format"
    );
}

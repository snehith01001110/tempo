//! The signer end to end: a licence it writes verifies against the public key it prints.
//! The key is made here from a fixed seed: a TEST-ONLY key, worthless outside this test.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;

use dj_licence::{Day, Verifier, unhex};

fn sign() -> Command {
    Command::new(env!("CARGO_BIN_EXE_dj-licence-sign"))
}

#[test]
fn a_signed_licence_verifies_against_the_printed_key() {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("TEST-ONLY-key");
    std::fs::write(&key, "07".repeat(32)).unwrap();
    let out = sign()
        .arg("public-key")
        .arg("--key")
        .arg(&key)
        .output()
        .unwrap();
    assert!(out.status.success());
    let public = unhex::<32>(&String::from_utf8(out.stdout).unwrap()).unwrap();
    let file = dir.path().join("licence.txt");
    let st = sign()
        .args(["sign", "--key"])
        .arg(&key)
        .args([
            "--licensee",
            "Test Buyer",
            "--major",
            "1",
            "--issued",
            "2026-12-03",
        ])
        .args(["--expires", "2027-12-03", "--id", "TEST-1", "--out"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(st.success());
    let text = std::fs::read_to_string(&file).unwrap();
    let v = Verifier::new(&[public], &[], dj_core::PRODUCT_NAME, 1);
    let l = v.verify(&text, Day::parse("2027-01-01").unwrap()).unwrap();
    assert_eq!(l.licensee, "Test Buyer");
    assert_eq!(l.expires, Day::parse("2027-12-03"));
    // A bad date or a bad key file is refused, and nothing is written.
    let bad = sign()
        .args(["sign", "--key"])
        .arg(&key)
        .args([
            "--licensee",
            "X",
            "--major",
            "1",
            "--issued",
            "2026-02-30",
            "--id",
            "T",
        ])
        .output()
        .unwrap();
    assert!(!bad.status.success());
    std::fs::write(&key, "not a key").unwrap();
    let bad = sign()
        .arg("public-key")
        .arg("--key")
        .arg(&key)
        .output()
        .unwrap();
    assert!(!bad.status.success());
}

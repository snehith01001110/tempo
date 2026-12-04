//! RL-07: no secret or key is in the repository. Signing identities, notary profiles and the
//! update feed's private key are the owner's and live in their keychain, never here; the app's
//! update settings are empty by default (ADR 0040).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every file git tracks.
fn tracked() -> Vec<PathBuf> {
    let out = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(root())
        .output()
        .expect("git ls-files");
    assert!(out.status.success(), "git ls-files failed");
    out.stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| root().join(String::from_utf8_lossy(p).as_ref()))
        .collect()
}

/// The headers that open a private key in PEM, OpenSSH and PGP form, put together here so this
/// file does not hold one itself.
fn headers() -> Vec<String> {
    let dash = "-".repeat(5);
    vec![
        format!("{dash}BEGIN PRIVATE KEY{dash}"),
        format!("{dash}BEGIN ENCRYPTED PRIVATE KEY{dash}"),
        format!("{dash}BEGIN RSA PRIVATE KEY{dash}"),
        format!("{dash}BEGIN EC PRIVATE KEY{dash}"),
        format!("{dash}BEGIN DSA PRIVATE KEY{dash}"),
        format!("{dash}BEGIN OPENSSH PRIVATE KEY{dash}"),
        format!("{dash}BEGIN PGP PRIVATE KEY BLOCK{dash}"),
    ]
}

#[test]
fn no_private_key_is_tracked() {
    let headers = headers();
    let mut found = Vec::new();
    for path in tracked() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let lower = name.to_lowercase();
        if [".p12", ".pfx", ".key", ".keychain", ".keychain-db"]
            .iter()
            .any(|ext| lower.ends_with(ext))
        {
            found.push(format!("{}: a key or keychain file", path.display()));
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        for h in &headers {
            if text.contains(h.as_str()) {
                found.push(format!("{}: {h}", path.display()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "private keys in the repository: {found:#?}"
    );
}

#[test]
fn the_app_names_no_update_feed_or_key_by_default() {
    let plist = std::fs::read_to_string(root().join("app/Info.plist")).expect("app/Info.plist");
    for key in ["SUFeedURL", "SUPublicEDKey"] {
        let at = plist
            .find(&format!("<key>{key}</key>"))
            .unwrap_or_else(|| panic!("{key} is in app/Info.plist"));
        let rest = &plist[at..];
        let value = rest
            .lines()
            .nth(1)
            .expect("a value after the key")
            .trim()
            .to_owned();
        assert_eq!(value, "<string></string>", "{key} must be empty by default");
    }
    assert!(
        plist.contains("<key>SUEnableAutomaticChecks</key>\n\t<false/>"),
        "automatic update checks are off"
    );
    assert!(
        !plist.contains("SUPrivateEDKey"),
        "the private key is never in a bundle"
    );
}

#[test]
fn the_check_finds_a_key_header() {
    // The scan above would see one: the header as a key file starts.
    let sample = format!("{}\nMC4CAQAwBQYDK2VwBCIEI\n", headers()[0]);
    assert!(headers().iter().any(|h| sample.contains(h.as_str())));
}

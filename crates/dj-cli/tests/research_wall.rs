//! The wall between the two builds (ADR 0024, M10 ST-01), checked on the `dj` binary itself.
//!
//! Without the `research-models` feature the binary must not contain a single research-only
//! manifest entry: neither its pinned hash nor its download address. With the feature (the
//! personal build) it must, which shows the search can see them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[test]
fn research_entries_are_in_the_binary_only_with_the_feature() {
    let binary = std::fs::read(env!("CARGO_BIN_EXE_dj")).expect("the dj binary");
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models/MANIFEST.research.toml"),
    )
    .expect("models/MANIFEST.research.toml");
    let manifest: toml::Table = toml::from_str(&text).expect("research manifest parses");
    let entries = manifest["model"].as_array().expect("model entries");
    assert!(!entries.is_empty());
    for entry in entries {
        let name = entry["name"].as_str().unwrap();
        for key in ["sha256", "url"] {
            let value = entry[key].as_str().unwrap();
            let found = contains(&binary, value);
            if cfg!(feature = "research-models") {
                assert!(found, "{name}: {key} missing from the personal build");
            } else {
                assert!(!found, "{name}: {key} is in the default build (ADR 0024)");
            }
        }
    }
}

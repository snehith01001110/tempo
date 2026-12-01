//! The model manifest (`models/MANIFEST.toml`), embedded at compile time.
//!
//! `scripts/fetch-models` downloads the files; this module is what the analyzers use to verify
//! a file before loading it, so a model swapped on disk can never be used silently.

use serde::Deserialize;

/// The manifest text as built into the binary.
pub const MANIFEST_TOML: &str = include_str!("../../../models/MANIFEST.toml");

/// Parsed manifest.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Format version.
    pub manifest_version: u32,
    /// The model files.
    pub model: Vec<ModelEntry>,
}

/// One model file and its provenance.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelEntry {
    /// Stable name used in code, e.g. `beat_this_full`.
    pub name: String,
    /// File name inside the models directory.
    pub file: String,
    /// Fetch sets this file belongs to (`small`, `full`).
    pub sets: Vec<String>,
    /// Pinned SHA-256, lowercase hex.
    pub sha256: String,
    /// Exact size in bytes.
    pub size_bytes: u64,
    /// Download URL (pinned to a commit or release asset).
    pub url: String,
    /// SPDX license of the weights.
    pub license: String,
    /// Where the license text is.
    pub license_url: String,
    /// Upstream project.
    pub upstream: String,
    /// Which trained checkpoint the file was converted from.
    pub checkpoint: String,
    /// Who converted it and how.
    pub converted_by: String,
    /// Date the entry was verified.
    pub retrieved: String,
    /// What is known about the training data's terms.
    pub training_data_note: String,
}

impl Manifest {
    /// The manifest built into this binary.
    pub fn embedded() -> Result<Self, toml::de::Error> {
        toml::from_str(MANIFEST_TOML)
    }

    /// Looks up an entry by name.
    pub fn get(&self, name: &str) -> Option<&ModelEntry> {
        self.model.iter().find(|m| m.name == name)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn allowed_licenses() -> HashSet<String> {
        let deny: toml::Table =
            toml::from_str(include_str!("../../../deny.toml")).expect("deny.toml parses");
        deny["licenses"]["allow"]
            .as_array()
            .expect("licenses.allow is an array")
            .iter()
            .map(|v| v.as_str().expect("license is a string").to_owned())
            .collect()
    }

    #[test]
    fn manifest_parses_and_every_entry_is_complete() {
        let manifest = Manifest::embedded().unwrap();
        assert_eq!(manifest.manifest_version, 1);
        let mut names = HashSet::new();
        let mut files = HashSet::new();
        for m in &manifest.model {
            assert!(names.insert(&m.name), "duplicate name {}", m.name);
            assert!(files.insert(&m.file), "duplicate file {}", m.file);
            assert_eq!(m.sha256.len(), 64, "{}", m.name);
            assert!(
                m.sha256
                    .bytes()
                    .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
                "{}: sha256 must be lowercase hex",
                m.name
            );
            assert!(m.size_bytes > 0);
            assert!(m.url.starts_with("https://"), "{}", m.url);
            for field in [
                &m.license_url,
                &m.upstream,
                &m.checkpoint,
                &m.converted_by,
                &m.retrieved,
                &m.training_data_note,
            ] {
                assert!(
                    !field.trim().is_empty(),
                    "{}: provenance field empty",
                    m.name
                );
            }
        }
    }

    #[test]
    fn model_licenses_are_on_the_cargo_deny_allowlist() {
        let allowed = allowed_licenses();
        for m in Manifest::embedded().unwrap().model {
            assert!(
                allowed.contains(&m.license),
                "{}: license {} is not in deny.toml's allowlist",
                m.name,
                m.license
            );
        }
    }

    #[test]
    fn raw_github_urls_are_pinned_to_a_commit() {
        for m in Manifest::embedded().unwrap().model {
            if let Some(rest) = m.url.strip_prefix("https://raw.githubusercontent.com/") {
                let reference = rest.split('/').nth(2).unwrap_or_default();
                assert!(
                    reference.len() == 40 && reference.bytes().all(|c| c.is_ascii_hexdigit()),
                    "{}: raw URL must name a full commit hash, not {reference:?}",
                    m.name
                );
            }
        }
    }

    #[test]
    fn each_set_has_the_front_end_and_one_beat_model() {
        let manifest = Manifest::embedded().unwrap();
        for set in ["small", "full"] {
            let members: Vec<&str> = manifest
                .model
                .iter()
                .filter(|m| m.sets.iter().any(|s| s == set))
                .map(|m| m.name.as_str())
                .collect();
            assert!(members.contains(&"beat_this_mel"), "{set}: {members:?}");
            let beat_models = members.iter().filter(|n| **n != "beat_this_mel").count();
            assert_eq!(beat_models, 1, "{set}: {members:?}");
        }
    }

    #[test]
    fn manifest_stays_parseable_by_the_fetch_script() {
        // scripts/fetch-models reads the file with awk: one `key = value` per line.
        for (i, line) in MANIFEST_TOML.lines().enumerate() {
            let line = line.trim();
            let ok = line.is_empty()
                || line.starts_with('#')
                || line == "[[model]]"
                || line.split_once(" = ").is_some_and(|(k, _)| {
                    !k.is_empty()
                        && k.bytes()
                            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
                });
            assert!(ok, "MANIFEST.toml line {}: {line:?}", i + 1);
        }
    }
}

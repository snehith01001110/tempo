//! The model manifest (`models/MANIFEST.toml`), embedded at compile time.
//!
//! `scripts/fetch-models` downloads the files; this module is what the analyzers use to verify
//! a file before loading it, so a model swapped on disk can never be used silently.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::traits::AnalysisError;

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
    /// SPDX license of the code that defines and converted the model.
    pub code_license: String,
    /// Where the code's license text is.
    pub code_license_url: String,
    /// SPDX license of the published weights.
    pub weights_license: String,
    /// Where the weights' license text is.
    pub weights_license_url: String,
    /// Upstream project.
    pub upstream: String,
    /// Which trained checkpoint the file was converted from.
    pub checkpoint: String,
    /// Who converted it and how.
    pub converted_by: String,
    /// Date the entry was verified.
    pub retrieved: String,
    /// What the model was trained on, as far as is known.
    pub training_data: String,
    /// What is known about the training data's terms.
    pub training_data_note: String,
    /// License texts that travel with the file, relative to the manifest's directory
    /// (`models/licenses/...`).
    pub license_files: Vec<String>,
    /// Whether the file may ship in the sellable build.
    pub ship: Ship,
    /// Why.
    pub ship_note: String,
}

/// Whether a model file may ship in the sellable build (M10, RL-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ship {
    /// Cleared to ship, with its license files beside it.
    Yes,
    /// Never ships (for example research-only weights).
    No,
    /// Does not ship until counsel has answered the question its `ship_note` names.
    Counsel,
}

impl ModelEntry {
    /// Whether this file may go into the sellable build today.
    pub fn may_ship(&self) -> bool {
        self.ship == Ship::Yes
    }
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

/// A directory of model files, verified against the embedded manifest before use.
///
/// Verification (size and SHA-256) runs once per file per process. A missing or mismatched
/// file yields [`AnalysisError::ModelUnavailable`], and the caller falls back to DSP.
pub struct ModelStore {
    dir: PathBuf,
    manifest: Option<Manifest>,
    verified: Mutex<HashMap<String, Result<PathBuf, String>>>,
}

impl ModelStore {
    /// A store rooted at `dir`.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            manifest: Manifest::embedded().ok(),
            verified: Mutex::new(HashMap::new()),
        }
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The manifest entry for `name`.
    pub fn entry(&self, name: &str) -> Option<&ModelEntry> {
        self.manifest.as_ref()?.get(name)
    }

    /// Whether `name` is present and verifies.
    pub fn is_available(&self, name: &str) -> bool {
        self.verified_path(name).is_ok()
    }

    /// The path of `name` if the file exists and matches the manifest.
    pub fn verified_path(&self, name: &str) -> Result<PathBuf, AnalysisError> {
        let mut cache = self
            .verified
            .lock()
            .map_err(|_| AnalysisError::ModelUnavailable("model cache poisoned".to_owned()))?;
        let result = cache
            .entry(name.to_owned())
            .or_insert_with(|| self.verify(name))
            .clone();
        result.map_err(AnalysisError::ModelUnavailable)
    }

    fn verify(&self, name: &str) -> Result<PathBuf, String> {
        let entry = self
            .entry(name)
            .ok_or_else(|| format!("{name} is not in the model manifest"))?;
        let path = self.dir.join(&entry.file);
        let meta = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.len() != entry.size_bytes {
            return Err(format!(
                "{}: size {} differs from the manifest ({})",
                path.display(),
                meta.len(),
                entry.size_bytes
            ));
        }
        let digest = sha256_file(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if digest != entry.sha256 {
            return Err(format!(
                "{}: SHA-256 {digest} differs from the manifest",
                path.display()
            ));
        }
        Ok(path)
    }
}

/// Lowercase hex SHA-256 of a file.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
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
                &m.code_license_url,
                &m.weights_license_url,
                &m.upstream,
                &m.checkpoint,
                &m.converted_by,
                &m.retrieved,
                &m.training_data,
                &m.training_data_note,
                &m.ship_note,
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
            for license in [&m.code_license, &m.weights_license] {
                assert!(
                    allowed.contains(license),
                    "{}: license {license} is not in deny.toml's allowlist",
                    m.name
                );
            }
            for url in [&m.code_license_url, &m.weights_license_url] {
                assert!(url.starts_with("https://"), "{}: {url}", m.name);
            }
        }
    }

    #[test]
    fn every_entry_carries_its_license_texts() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../models");
        for m in Manifest::embedded().unwrap().model {
            assert!(!m.license_files.is_empty(), "{}: no license_files", m.name);
            for file in &m.license_files {
                assert!(
                    file.starts_with("licenses/") && !file.contains(".."),
                    "{}: license file {file} must be under models/licenses/",
                    m.name
                );
                let text = std::fs::read_to_string(dir.join(file))
                    .unwrap_or_else(|e| panic!("{}: {file}: {e}", m.name));
                assert!(
                    text.contains("Copyright") && text.contains(&m.weights_license),
                    "{}: {file} does not look like the {} license text",
                    m.name,
                    m.weights_license
                );
            }
        }
    }

    #[test]
    fn ship_decisions_are_explicit() {
        // A file that may ship needs every licence text beside it (checked above) and a
        // reason; one that may not names why. Today nothing trained is cleared.
        let manifest: Manifest = Manifest::embedded().unwrap();
        let shippable: Vec<&str> = manifest
            .model
            .iter()
            .filter(|m| m.may_ship())
            .map(|m| m.name.as_str())
            .collect();
        assert_eq!(shippable, ["beat_this_mel"]);
        let bad: Result<Manifest, _> =
            toml::from_str(&MANIFEST_TOML.replacen("ship = \"yes\"", "ship = \"maybe\"", 1));
        assert!(bad.is_err(), "an unknown ship value must not parse");
        let missing: Result<Manifest, _> =
            toml::from_str(&MANIFEST_TOML.replacen("training_data = ", "# training_data = ", 1));
        assert!(
            missing.is_err(),
            "a missing provenance field must not parse"
        );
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
    fn store_rejects_missing_and_tampered_files() {
        let dir = std::env::temp_dir().join(format!("dj-models-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = ModelStore::new(&dir);
        assert!(!store.is_available("beat_this_mel"));
        // Right size, wrong content.
        let entry = store.entry("beat_this_mel").unwrap().clone();
        std::fs::write(dir.join(&entry.file), vec![0u8; entry.size_bytes as usize]).unwrap();
        let fresh = ModelStore::new(&dir);
        let err = fresh
            .verified_path("beat_this_mel")
            .unwrap_err()
            .to_string();
        assert!(err.contains("SHA-256"), "{err}");
        assert!(fresh.verified_path("no_such_model").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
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

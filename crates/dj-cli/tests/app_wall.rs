//! The wall between the two apps (ADR 0024, 0040), at the scripts that build and release them.
//!
//! The personal app (`scripts/app --personal`) is the same app as the sellable one, built with
//! research-only models; it is never distributed. `scripts/release --check` is the wall a release
//! (and every sellable `scripts/app` build) passes before anything is packed: it must refuse a
//! personal bundle, and each of the personal app's marks on its own. The scripts must also
//! refuse to make a personal release or a signed personal app. Bundles here are made by hand
//! (no build), so the test is quick; `scripts/app-check --personal` runs the wall on a real one.
#![cfg(target_os = "macos")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The pinned hash of every research-only model (models/MANIFEST.research.toml).
fn research_hashes() -> Vec<String> {
    let text = std::fs::read_to_string(root().join("models/MANIFEST.research.toml")).unwrap();
    let manifest: toml::Table = toml::from_str(&text).unwrap();
    manifest["model"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["sha256"].as_str().unwrap().to_owned())
        .collect()
}

/// What a bundle made by hand holds.
#[derive(Clone)]
struct Fake {
    kind: &'static str,
    id: &'static str,
    /// The engine holds a research-only model's hash (built with `research-models`).
    research_engine: bool,
    /// Files under `Contents/Resources/models`, besides the manifest and a licence text.
    models: Vec<&'static str>,
    /// `Contents/Resources/config.toml` (the personal app's settings).
    config: bool,
}

fn sellable() -> Fake {
    Fake {
        kind: "sellable",
        id: "local.dj.app",
        research_engine: false,
        models: vec!["mel_spectrogram.onnx"],
        config: false,
    }
}

fn personal() -> Fake {
    Fake {
        kind: "personal",
        id: "local.dj.app.personal",
        research_engine: true,
        models: vec![
            "mel_spectrogram.onnx",
            "beat_this_small.onnx",
            "beat_this.onnx",
            "htdemucs.onnx",
            "MANIFEST.research.toml",
        ],
        config: true,
    }
}

fn make(dir: &Path, name: &str, f: &Fake) -> PathBuf {
    let app = dir.join(format!("{name}.app"));
    let contents = app.join("Contents");
    let models = contents.join("Resources/models");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::create_dir_all(models.join("licenses")).unwrap();
    std::fs::write(
        contents.join("Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleIdentifier</key><string>{}</string>\n<key>DJBuildKind</key><string>{}</string>\n</dict></plist>\n",
            f.id, f.kind
        ),
    )
    .unwrap();
    let mut engine = b"\x7fELF not really an engine\n".to_vec();
    if f.research_engine {
        for h in research_hashes() {
            engine.extend_from_slice(h.as_bytes());
            engine.push(0);
        }
    }
    std::fs::write(contents.join("MacOS/dj-engine"), engine).unwrap();
    std::fs::write(models.join("MANIFEST.toml"), "# the manifest\n").unwrap();
    std::fs::write(models.join("licenses/beat_this-MIT.txt"), "MIT\n").unwrap();
    for m in &f.models {
        std::fs::write(models.join(m), b"weights").unwrap();
    }
    if f.config {
        std::fs::write(
            contents.join("Resources/config.toml"),
            "[analysis.stems]\nallow_research_models = true\n",
        )
        .unwrap();
    }
    app
}

/// `scripts/release --check APP`: whether it passed, and what it said on standard error.
fn check(app: &Path) -> (bool, String) {
    let out = Command::new(root().join("scripts/release"))
        .arg("--check")
        .arg(app)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn release_passes_the_sellable_app_and_refuses_the_personal_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (ok, err) = check(&make(tmp.path(), "dj", &sellable()));
    assert!(ok, "the sellable app was refused: {err}");

    let (ok, err) = check(&make(tmp.path(), "dj Personal", &personal()));
    assert!(!ok, "the personal app passed the wall");
    assert!(err.contains("not the sellable build"), "{err}");
    for why in [
        "build kind is \"personal\"",
        "bundle identifier (local.dj.app.personal)",
        "config.toml",
        "research-only model's hash",
        "models/beat_this_small.onnx",
        "models/beat_this.onnx",
        "models/htdemucs.onnx",
        "models/MANIFEST.research.toml",
    ] {
        assert!(err.contains(why), "no reason naming {why}: {err}");
    }
}

/// Each of the personal app's marks is refused on its own, so changing one (a renamed bundle,
/// a plist edited by hand) never lets the rest through.
#[test]
fn release_refuses_each_personal_mark_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let variants: Vec<(&str, Fake)> = vec![
        (
            "kind",
            Fake {
                kind: "personal",
                ..sellable()
            },
        ),
        (
            "id",
            Fake {
                id: "com.example.dj.personal",
                ..sellable()
            },
        ),
        (
            "engine",
            Fake {
                research_engine: true,
                ..sellable()
            },
        ),
        (
            "config",
            Fake {
                config: true,
                ..sellable()
            },
        ),
        (
            "counsel-model",
            Fake {
                models: vec!["mel_spectrogram.onnx", "beat_this_small.onnx"],
                ..sellable()
            },
        ),
        (
            "research-model",
            Fake {
                models: vec!["mel_spectrogram.onnx", "htdemucs.onnx"],
                ..sellable()
            },
        ),
    ];
    for (name, f) in variants {
        let (ok, err) = check(&make(tmp.path(), name, &f));
        assert!(!ok, "{name}: passed the wall");
        assert!(err.contains("not the sellable build"), "{name}: {err}");
    }
}

#[test]
fn the_scripts_refuse_a_personal_release_and_a_signed_personal_app() {
    let run = |script: &str, args: &[&str]| {
        let out = Command::new(root().join(script))
            .args(args)
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    // Both refuse before building anything.
    let (code, err) = run("scripts/release", &["--personal"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("ADR 0024"), "{err}");
    let (code, err) = run("scripts/release", &["--features", "research-models"]);
    assert_eq!(code, Some(2), "{err}");
    let (code, err) = run(
        "scripts/app",
        &["--personal", "--sign", "Developer ID Application: X"],
    );
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("--sign is refused"), "{err}");
    let (code, err) = run(
        "scripts/app",
        &["--sign", "Developer ID Application: X", "--personal"],
    );
    assert_eq!(code, Some(2), "{err}");
    let (code, err) = run("scripts/app", &["--features", "research-models"]);
    assert_eq!(code, Some(2), "{err}");
    assert!(err.contains("scripts/app --personal"), "{err}");
}

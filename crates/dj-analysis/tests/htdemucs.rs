//! The htdemucs splitter on a fixture (M10 ST-02): personal build only, and only where the
//! research weights have been fetched (`scripts/fetch-models --set research`, then
//! `DJ_MODELS_DIR`, else the repository's `models/`). Skipped otherwise, as CI is.
#![cfg(feature = "research-models")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;

use dj_analysis::StemSeparator;
use dj_analysis::htdemucs::HtDemucs;
use dj_analysis::models::ModelStore;
use dj_core::decode::DecodedAudio;
use dj_core::stems::Stem;

fn models() -> Option<PathBuf> {
    let dir = std::env::var_os("DJ_MODELS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models"));
    dir.join("htdemucs.onnx").exists().then_some(dir)
}

/// Twelve seconds of a fixture: two chunks, so the cross-fade between them is exercised.
fn clip() -> DecodedAudio {
    let spec = dj_fixtures::songs().remove(0);
    let rendered = dj_fixtures::render(&spec);
    let at = rendered.truth.sample_rate_hz as usize * 30;
    let n = rendered.truth.sample_rate_hz as usize * 12;
    DecodedAudio {
        sample_rate_hz: rendered.truth.sample_rate_hz,
        channels: vec![
            rendered.left[at..at + n].to_vec(),
            rendered.right[at..at + n].to_vec(),
        ],
        gapless_trimmed: true,
        codec: "pcm".to_owned(),
    }
}

#[test]
fn two_runs_give_identical_stems_in_the_files_shape() {
    let Some(dir) = models() else {
        println!("skipped: no htdemucs.onnx (scripts/fetch-models --set research)");
        return;
    };
    let audio = clip();
    let store = ModelStore::with_research_models(&dir, true);
    let mut first = HtDemucs::load(&store, 4).unwrap();
    assert!(
        first.id().starts_with("htdemucs:abaac48b:"),
        "{}",
        first.id()
    );
    assert!(!first.declaration().may_ship);
    let a = first.separate(&audio).unwrap();
    drop(first);
    let b = HtDemucs::load(&store, 4).unwrap().separate(&audio).unwrap();
    assert_eq!(a.stems.len(), 4);
    for stem in Stem::ALL {
        let (x, y) = (a.get(stem).unwrap(), b.get(stem).unwrap());
        assert_eq!(x.len(), 2);
        for (cx, cy) in x.iter().zip(y) {
            assert_eq!(cx.len(), audio.frames());
            assert!(cx.iter().all(|v| v.is_finite()));
            assert!(
                cx.iter().zip(cy).all(|(p, q)| p.to_bits() == q.to_bits()),
                "{} differs between runs",
                stem.name()
            );
        }
    }
    // The four stems account for the mix (the model's outputs are not constrained to sum to
    // it exactly; within 30 dB says nothing is lost or doubled).
    let (mut err, mut sig) = (0.0f64, 0.0f64);
    for (c, m) in audio.channels.iter().enumerate() {
        for (i, &v) in m.iter().enumerate() {
            let sum: f32 = a.stems.iter().map(|(_, ch)| ch[c][i]).sum();
            err += f64::from(sum - v).powi(2);
            sig += f64::from(v).powi(2);
        }
    }
    let r = 10.0 * (err / sig).log10();
    println!("four stems vs the mix: {r:.1} dB");
    assert!(r < -30.0, "{r:.1} dB");
}

#[test]
fn the_weights_are_refused_unless_research_models_are_allowed() {
    let Some(dir) = models() else {
        return;
    };
    let store = ModelStore::with_research_models(&dir, false);
    let err = HtDemucs::load(&store, 1).err().expect("refused");
    assert!(err.to_string().contains("allow_research_models"), "{err}");
}

//! Stored stems against the decoded file, for every supported file format (M10 ST-03).
//!
//! A fixture's exact stems are stored as a separator would store them; loading them with the
//! decoded file must give back the three stored stems within one 16-bit step and four stems
//! that sum to the decoded file with a residual below -90 dB, whatever the format.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::process::Command;

use dj_analysis::decode::SymphoniaDecoder;
use dj_core::decode::{DecodedAudio, Decoder};
use dj_core::ids::{Digest, TrackId};
use dj_core::stems::{Stem, StemAudio, StemStore};
use dj_fixtures::{Rendered, WavFormat};
use dj_library::FsStemStore;
use dj_library::stems::STORED_STEMS;

/// The fixture's stems, cut or padded to the decoded file's length (a lossy codec's priming
/// and padding move the audio a little; the property under test does not depend on it).
fn stems_for(rendered: &Rendered, decoded: &DecodedAudio) -> StemAudio {
    let frames = decoded.frames();
    StemAudio {
        sample_rate_hz: decoded.sample_rate_hz,
        stems: rendered
            .stems
            .stems
            .iter()
            .map(|(stem, channels)| {
                let fitted = channels
                    .iter()
                    .map(|c| {
                        let mut c = c.clone();
                        c.resize(frames, 0.0);
                        c
                    })
                    .collect();
                (*stem, fitted)
            })
            .collect(),
    }
}

fn residual_db(a: &StemAudio, mix: &[Vec<f32>]) -> f64 {
    let (mut err, mut sig) = (0.0f64, 0.0f64);
    for (c, m) in mix.iter().enumerate() {
        for (i, &x) in m.iter().enumerate() {
            let sum: f32 = a.stems.iter().map(|(_, ch)| ch[c][i]).sum();
            err += f64::from(sum - x).powi(2);
            sig += f64::from(x).powi(2);
        }
    }
    10.0 * (err.max(1e-30) / sig).log10()
}

/// Stores, loads and checks; returns the entry's bytes on disk.
fn check(store: &FsStemStore, label: &str, rendered: &Rendered, file: &Path) -> u64 {
    let decoded = SymphoniaDecoder.decode(file).unwrap();
    let stems = stems_for(rendered, &decoded);
    let track = TrackId(Digest::of_bytes(label.as_bytes()));
    store.save(track, "fixture:1", &stems).unwrap();
    let loaded = store
        .load(
            track,
            "fixture:1",
            decoded.sample_rate_hz,
            &decoded.channels,
        )
        .unwrap()
        .unwrap();
    for stem in STORED_STEMS {
        let (original, back) = (stems.get(stem).unwrap(), loaded.get(stem).unwrap());
        let peak = original
            .iter()
            .flatten()
            .fold(1.0f32, |m, v| m.max(v.abs()));
        let step = peak / 32_768.0;
        for (a, b) in original.iter().zip(back) {
            let worst = a
                .iter()
                .zip(b)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0, f32::max);
            assert!(worst <= step, "{label} {}: {worst} > {step}", stem.name());
        }
    }
    assert!(loaded.get(Stem::Other).is_some());
    let r = residual_db(&loaded, &decoded.channels);
    assert!(r < -90.0, "{label}: four stems vs the file {r:.1} dB");
    let bytes = store
        .entries()
        .unwrap()
        .into_iter()
        .find(|e| e.track == track)
        .unwrap()
        .bytes;
    println!(
        "{label:>5}: {} Hz, {:.1} s, residual {r:.1} dB, {:.1} MB stored",
        decoded.sample_rate_hz,
        decoded.frames() as f64 / f64::from(decoded.sample_rate_hz),
        bytes as f64 / 1e6
    );
    bytes
}

fn afconvert(wav: &Path, out: PathBuf, args: &[&str]) -> Option<PathBuf> {
    let ok = Command::new("afconvert")
        .args(args)
        .arg(wav)
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    ok.then_some(out)
}

#[test]
fn stems_sum_to_the_decoded_file_in_every_format() {
    let tmp = tempfile::tempdir().unwrap();
    let store = FsStemStore::new(tmp.path().join("stems"));
    let spec = dj_fixtures::songs().remove(0).at_length(120.0);
    let rendered = dj_fixtures::render(&spec);
    let wav = dj_fixtures::write_fixture(tmp.path(), &rendered, WavFormat::Pcm16).unwrap();
    check(&store, "wav", &rendered, &wav);

    // FLAC, written here with the same encoder the store uses.
    let decoded = SymphoniaDecoder.decode(&wav).unwrap();
    let flac = tmp.path().join("song.flac");
    let mut interleaved: Vec<i32> = (0..decoded.frames())
        .flat_map(|i| {
            decoded
                .channels
                .iter()
                .map(move |c| (c[i] * 32_768.0).round() as i32)
        })
        .collect();
    // Whole blocks: symphonia cannot read flacenc's short last block (see the store).
    interleaved.resize(decoded.frames().div_ceil(4096) * 4096 * 2, 0);
    let source = flacenc::source::MemSource::from_samples(&interleaved, 2, 16, 44_100);
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    let config = flacenc::config::Encoder::default().into_verified().unwrap();
    let stream = flacenc::encode_with_fixed_block_size(&config, source, 4096).unwrap();
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).unwrap();
    std::fs::write(&flac, sink.into_inner()).unwrap();
    check(&store, "flac", &rendered, &flac);

    // MP3: the committed fixture and its source.
    let mp3_spec = dj_fixtures::mp3_sources().remove(0);
    let mp3_rendered = dj_fixtures::render(&mp3_spec);
    let mp3 =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mp3/mp3_source_124.cbr128.mp3");
    check(&store, "mp3", &mp3_rendered, &mp3);

    // The formats macOS can write: AIFF, AAC and ALAC in MP4. Skipped where afconvert is not
    // installed (it is on every Mac, CI's included).
    for (label, name, args) in [
        ("aiff", "song.aiff", &["-f", "AIFF", "-d", "BEI16"][..]),
        (
            "aac",
            "song.m4a",
            &["-f", "m4af", "-d", "aac", "-b", "192000"][..],
        ),
        ("alac", "song-alac.m4a", &["-f", "m4af", "-d", "alac"][..]),
    ] {
        match afconvert(&wav, tmp.path().join(name), args) {
            Some(file) => {
                check(&store, label, &rendered, &file);
            }
            None => println!("{label:>5}: skipped (no afconvert)"),
        }
    }
}

/// The size budget (ST-03): a 4-minute song's stems in at most 100 MB. Synthetic stems compress
/// better than real ones; the real-music number is recorded with ST-02's separation.
#[test]
fn a_four_minute_songs_stems_fit_the_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let store = FsStemStore::new(tmp.path().join("stems"));
    let spec = dj_fixtures::songs().remove(0).at_length(240.0);
    let rendered = dj_fixtures::render(&spec);
    let wav = dj_fixtures::write_fixture(tmp.path(), &rendered, WavFormat::Pcm16).unwrap();
    let bytes = check(&store, "4 min", &rendered, &wav);
    assert!(bytes <= 100_000_000, "{bytes} bytes");
}

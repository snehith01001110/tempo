//! Key detection from chroma and key templates (ADR 0004).

use dj_core::analysis::BeatGrid;
use dj_core::config::{KeyConfig, KeyProfile};
use dj_core::music::KeyRelation;
use dj_core::music::{Key, KeyEstimate, Mode, PitchClass};

use crate::chroma::Harmony;

/// Krumhansl-Kessler probe-tone profiles, tonic first.
const KK_MAJOR: [f32; 12] = [
    6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88,
];
const KK_MINOR: [f32; 12] = [
    6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17,
];

/// Key detector version (part of provenance).
pub const KEY_DETECTOR_VERSION: u32 = 2;

/// Relative keys within this correlation of each other are decided by phrase-start bass.
const RELATIVE_TIE_MARGIN: f32 = 0.1;

/// Identity recorded in provenance.
pub fn key_detector_id(cfg: &KeyConfig) -> String {
    let profile = match cfg.profile {
        KeyProfile::KrumhanslKessler => "kk",
    };
    format!("chroma_{profile}:{KEY_DETECTOR_VERSION}")
}

fn pearson(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let ma = a.iter().sum::<f32>() / 12.0;
    let mb = b.iter().sum::<f32>() / 12.0;
    let (mut num, mut da, mut db) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..12 {
        let (x, y) = (a[i] - ma, b[i] - mb);
        num += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 1e-12 || db <= 1e-12 {
        0.0
    } else {
        num / (da.sqrt() * db.sqrt())
    }
}

/// Estimates the key of a track from its harmony features.
///
/// Reports no key (zero confidence) when the material is percussive (little harmonic energy)
/// or atonal (flat chroma), instead of guessing.
pub(crate) fn detect(harmony: &Harmony, cfg: &KeyConfig, grid: Option<&BeatGrid>) -> KeyEstimate {
    let total_h: f64 = harmony.harmonic_energy.iter().map(|&x| f64::from(x)).sum();
    let total_p: f64 = harmony
        .percussive_energy
        .iter()
        .map(|&x| f64::from(x))
        .sum();
    let harmonic_ratio = if total_h + total_p > 0.0 {
        (total_h / (total_h + total_p)) as f32
    } else {
        0.0
    };
    // Track chroma: sum over frames, bass register counted once more (the bass carries roots).
    let mut chroma = [0.0f32; 12];
    for (frame, bass) in harmony.chroma.iter().zip(&harmony.bass_chroma) {
        for i in 0..12 {
            chroma[i] += frame[i] + bass[i];
        }
    }
    let sum: f32 = chroma.iter().sum();
    // Tonalness: one minus the spectral flatness of the track chroma (geometric over arithmetic
    // mean). Flat (noise-like) chroma gives 0; chroma concentrated on a scale gives more.
    let tonalness = if sum > 0.0 {
        let mean = sum / 12.0;
        let log_mean = chroma
            .iter()
            .map(|&v| (v.max(1e-9) / mean).ln())
            .sum::<f32>()
            / 12.0;
        (1.0 - log_mean.exp()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let no_key = KeyEstimate {
        key: None,
        confidence: 0.0,
        tonalness,
        harmonic_ratio,
    };
    if harmonic_ratio < cfg.min_harmonic_ratio || tonalness < cfg.min_tonalness || sum <= 0.0 {
        return no_key;
    }
    let (major, minor) = match cfg.profile {
        KeyProfile::KrumhanslKessler => (KK_MAJOR, KK_MINOR),
    };
    let mut scores: Vec<(f32, Key)> = Vec::with_capacity(24);
    for tonic in 0..12 {
        for (profile, mode) in [(&major, Mode::Major), (&minor, Mode::Minor)] {
            let mut rotated = [0.0f32; 12];
            for i in 0..12 {
                rotated[(i + tonic) % 12] = profile[i];
            }
            scores.push((
                pearson(&chroma, &rotated),
                Key::new(PitchClass::wrapping(tonic as i32), mode),
            ));
        }
    }
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (mut best, mut key) = scores[0];
    let mut runner_up = scores[1].0;
    // Relative major and minor share their notes; templates alone barely separate them. When
    // they are the top two and close, prefer the one whose tonic the bass plays more in the
    // first bar of each phrase (every fourth bar): phrases tend to begin on the tonic chord.
    let (second_score, second_key) = scores[1];
    if key.camelot().relation(second_key.camelot()) == KeyRelation::Relative
        && best - second_score < RELATIVE_TIE_MARGIN
        && let Some(grid) = grid
    {
        let tonic_weight = |k: Key| -> f32 {
            grid.downbeats()
                .filter(|b| b.bar >= 1 && (b.bar - 1) % 4 == 0)
                .filter_map(|b| grid.bar_start_s(b.bar + 1).map(|end| (b.time_s, end)))
                .map(|(start, end)| {
                    // The whole bar: bass lines often enter after the downbeat.
                    let c = harmony.chroma_between(start, end, true);
                    let total: f32 = c.iter().sum();
                    if total > 0.0 {
                        c[usize::from(k.tonic.index())] / total
                    } else {
                        0.0
                    }
                })
                .sum()
        };
        if tonic_weight(second_key) > tonic_weight(key) {
            (best, key, runner_up) = (second_score, second_key, best);
        }
    }
    // Confidence: how clearly the best key beats the runner-up, scaled by how well it fits.
    let confidence = (((best - runner_up) / 0.1).clamp(0.0, 1.0) * best.clamp(0.0, 1.0)).sqrt();
    KeyEstimate {
        key: Some(key),
        confidence,
        tonalness,
        harmonic_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore]
    #[allow(clippy::print_stdout)]
    fn key_probe() {
        let cfg = KeyConfig::default();
        let mut wrong = 0;
        for spec in dj_fixtures::catalog() {
            let r = dj_fixtures::render(&spec);
            let h = Harmony::new(&r.mono(), r.truth.sample_rate_hz, &cfg);
            let est = detect(&h, &cfg, None);
            let ok = est.key == r.truth.key;
            if !ok {
                wrong += 1;
            }
            println!(
                "{:26} truth={:6} got={:6} conf={:.2} tonal={:.2} harm={:.2} tuning={:+.1} {}",
                spec.name,
                r.truth.key.map_or("-".into(), |k| k.to_string()),
                est.key.map_or("-".into(), |k| k.to_string()),
                est.confidence,
                est.tonalness,
                est.harmonic_ratio,
                h.tuning_cents,
                if ok { "" } else { "WRONG" }
            );
        }
        println!("wrong: {wrong}");
    }
}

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
pub const KEY_DETECTOR_VERSION: u32 = 3;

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

/// Scores of all 24 keys for a chroma vector, best first.
fn ranked(chroma: &[f32; 12], cfg: &KeyConfig) -> Vec<(f32, Key)> {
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
                pearson(chroma, &rotated),
                Key::new(PitchClass::wrapping(tonic as i32), mode),
            ));
        }
    }
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    scores
}

/// The stretches that vote: `window_bars` bars at a time along the grid, else `window_s`.
fn windows(harmony: &Harmony, cfg: &KeyConfig, grid: Option<&BeatGrid>) -> Vec<(f64, f64)> {
    let end = harmony.chroma.len() as f64 / harmony.frame_rate.max(1e-9);
    let bars: Vec<f64> = grid
        .map(|g| {
            g.downbeats()
                .filter(|b| b.bar >= 1 && (b.bar - 1) % cfg.window_bars.max(1) as i32 == 0)
                .map(|b| b.time_s)
                .collect()
        })
        .unwrap_or_default();
    if bars.len() >= 2 {
        let mut out: Vec<(f64, f64)> = bars.windows(2).map(|w| (w[0], w[1])).collect();
        if let Some(&last) = bars.last()
            && end > last
        {
            out.push((last, end));
        }
        return out;
    }
    let step = f64::from(cfg.window_s).max(1.0);
    let mut out = Vec::new();
    let mut t = 0.0;
    while t < end {
        out.push((t, (t + step).min(end)));
        t += step;
    }
    out
}

/// Estimates the key of a track from its harmony features.
///
/// The key is the one whose profile best fits the whole track's chroma. The confidence is the
/// share of the track's stretches (eight bars, or fifteen seconds without a grid) that agree:
/// a song that stays in its key scores near 1, one that modulates or wanders scores low.
/// Reports no key (zero confidence) when the material is percussive (little harmonic energy).
/// There is no gate on the chroma's flatness: a song's chords spread its whole-track chroma
/// even when it is clearly in one key (TR-05).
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
    // Tonalness, reported for diagnostics: one minus the spectral flatness of the track chroma.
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
        margin: 0.0,
    };
    if harmonic_ratio < cfg.min_harmonic_ratio || sum <= 0.0 {
        return no_key;
    }

    // The key: the whole track's chroma against the key profiles.
    let scores = ranked(&chroma, cfg);
    let (best, mut key) = scores[0];
    // Relative major and minor share their notes; templates alone barely separate them. When
    // they are the top two and close, prefer the one whose tonic the bass plays more in the
    // first bar of each phrase (every fourth bar): phrases tend to begin on the tonic chord.
    let (second_score, second_key) = scores[1];
    if key.relation(second_key) == KeyRelation::Relative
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
            key = second_key;
        }
    }
    // Confidence: the share of the track's stretches (weighted by how clearly each decides)
    // whose own best key is this key or its relative, which shares its notes.
    let mut agree = 0.0f32;
    let mut total = 0.0f32;
    for (a, b) in windows(harmony, cfg, grid) {
        let (h, low) = (
            harmony.chroma_between(a, b, false),
            harmony.chroma_between(a, b, true),
        );
        let mut c = [0.0f32; 12];
        for i in 0..12 {
            c[i] = h[i] + low[i];
        }
        if c.iter().sum::<f32>() <= 0.0 {
            continue;
        }
        let r = ranked(&c, cfg);
        let weight = (r[0].0 - r[1].0).max(0.0) * r[0].0.max(0.0);
        total += weight;
        if matches!(
            key.relation(r[0].1),
            KeyRelation::Same | KeyRelation::Relative
        ) {
            agree += weight;
        }
    }
    let share = if total > 0.0 { agree / total } else { 0.0 };
    KeyEstimate {
        key: Some(key),
        confidence: share.clamp(0.0, 1.0),
        tonalness,
        harmonic_ratio,
        margin: (best - second_score).max(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Developer probe (TR-05): key agreement with a reference key finder on real music, for
    /// profile and bass-weight variants. `KEY_REF` is a JSON map from audio file path to
    /// `[tonic, minor]`. Prints aggregates only.
    #[test]
    #[ignore]
    #[allow(clippy::print_stdout, clippy::unwrap_used)]
    fn key_reference_probe() {
        let Some(reference) = std::env::var_os("KEY_REF") else {
            return;
        };
        let refs: std::collections::HashMap<String, (i32, bool)> =
            serde_json::from_str(&std::fs::read_to_string(reference).unwrap()).unwrap();
        const TEMPERLEY_MAJOR: [f32; 12] =
            [5.0, 2.0, 3.5, 2.0, 4.5, 4.0, 2.0, 4.5, 2.0, 3.5, 1.5, 4.0];
        const TEMPERLEY_MINOR: [f32; 12] =
            [5.0, 2.0, 3.5, 4.5, 2.0, 4.0, 2.0, 4.5, 3.5, 2.0, 1.5, 4.0];
        let variants: [(&str, [f32; 12], [f32; 12], f32); 4] = [
            ("kk, bass x1", KK_MAJOR, KK_MINOR, 1.0),
            ("kk, no bass", KK_MAJOR, KK_MINOR, 0.0),
            ("temperley, bass x1", TEMPERLEY_MAJOR, TEMPERLEY_MINOR, 1.0),
            ("temperley, no bass", TEMPERLEY_MAJOR, TEMPERLEY_MINOR, 0.0),
        ];
        let position =
            |t: i32, minor: bool| (((t - if minor { 9 } else { 0 }) * 7).rem_euclid(12), minor);
        let relation = |a: (i32, bool), b: (i32, bool)| {
            let ((na, ma), (nb, mb)) = (position(a.0, a.1), position(b.0, b.1));
            if (na, ma) == (nb, mb) {
                0
            } else if na == nb {
                1
            } else if ma == mb && ((na - nb).rem_euclid(12) == 1 || (na - nb).rem_euclid(12) == 11)
            {
                2
            } else {
                3
            }
        };
        let cfg = KeyConfig::default();
        let rate = dj_core::config::AnalysisConfig::default().sample_rate_hz;
        let decoder = crate::decode::SymphoniaDecoder;
        let mut tally = vec![[0usize; 4]; variants.len()];
        for (path, &truth) in &refs {
            let Ok(audio) = dj_core::decode::Decoder::decode(&decoder, std::path::Path::new(path))
            else {
                continue;
            };
            let Ok(mono) = crate::signal::resample(&audio.to_mono(), audio.sample_rate_hz, rate)
            else {
                continue;
            };
            let h = Harmony::new(&mono, rate, &cfg);
            for (v, (_, major, minor, bass)) in variants.iter().enumerate() {
                let mut chroma = [0.0f32; 12];
                for (frame, low) in h.chroma.iter().zip(&h.bass_chroma) {
                    for i in 0..12 {
                        chroma[i] += frame[i] + bass * low[i];
                    }
                }
                let mut best = (f32::MIN, (0, false));
                for tonic in 0..12 {
                    for (profile, is_minor) in [(major, false), (minor, true)] {
                        let mut rotated = [0.0f32; 12];
                        for i in 0..12 {
                            rotated[(i + tonic) % 12] = profile[i];
                        }
                        let r = pearson(&chroma, &rotated);
                        if r > best.0 {
                            best = (r, (tonic as i32, is_minor));
                        }
                    }
                }
                let key = best.1;
                tally[v][relation(key, truth)] += 1;
            }
        }
        for ((name, ..), t) in variants.iter().zip(&tally) {
            let n = t.iter().sum::<usize>().max(1) as f64;
            println!(
                "{name:20} exact {:.0}%, relative {:.0}%, fifth {:.0}%, other {:.0}% of {}",
                100.0 * t[0] as f64 / n,
                100.0 * t[1] as f64 / n,
                100.0 * t[2] as f64 / n,
                100.0 * t[3] as f64 / n,
                n
            );
        }
    }

    /// Developer probe (AN-05): for the files listed one per line in `KEY_FILES`, and for the
    /// fixtures without a key, the harmonic ratio, tonalness and the best key's correlation.
    /// Prints numbers only, never a path.
    #[test]
    #[ignore]
    #[allow(clippy::print_stdout, clippy::unwrap_used)]
    fn tonal_probe() {
        let cfg = KeyConfig::default();
        let rate = dj_core::config::AnalysisConfig::default().sample_rate_hz;
        let show = |h: &Harmony, label: &str| {
            let mut chroma = [0.0f32; 12];
            for (frame, bass) in h.chroma.iter().zip(&h.bass_chroma) {
                for i in 0..12 {
                    chroma[i] += frame[i] + bass[i];
                }
            }
            let est = detect(h, &cfg, None);
            let r = ranked(&chroma, &cfg);
            println!(
                "{label:24} harm {:.3} tonal {:.3} best r {:.3} margin {:.3}",
                est.harmonic_ratio,
                est.tonalness,
                r[0].0,
                r[0].0 - r[1].0
            );
        };
        for spec in dj_fixtures::catalog() {
            let r = dj_fixtures::render(&spec);
            if r.truth.key.is_none() || spec.name.starts_with("house_124") {
                show(
                    &Harmony::new(&r.mono(), r.truth.sample_rate_hz, &cfg),
                    &spec.name,
                );
            }
        }
        let Some(list) = std::env::var_os("KEY_FILES") else {
            return;
        };
        let decoder = crate::decode::SymphoniaDecoder;
        for (i, path) in std::fs::read_to_string(list).unwrap().lines().enumerate() {
            let Ok(audio) = dj_core::decode::Decoder::decode(&decoder, std::path::Path::new(path))
            else {
                continue;
            };
            let Ok(mono) = crate::signal::resample(&audio.to_mono(), audio.sample_rate_hz, rate)
            else {
                continue;
            };
            show(&Harmony::new(&mono, rate, &cfg), &format!("file {i}"));
        }
    }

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

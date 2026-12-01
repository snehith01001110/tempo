//! Self-consistency of the fixture catalog: the ground truth must describe the audio exactly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;

use dj_core::analysis::SectionRole;
use dj_fixtures::{DrumPattern, FixtureSpec, Rendered, catalog, find, mp3_sources, render};

fn all_rendered() -> Vec<Rendered> {
    catalog()
        .iter()
        .chain(mp3_sources().iter())
        .map(render)
        .collect()
}

#[test]
fn names_are_unique() {
    let mut seen = HashSet::new();
    for spec in catalog().iter().chain(mp3_sources().iter()) {
        assert!(seen.insert(spec.name.clone()), "duplicate {}", spec.name);
    }
}

#[test]
fn catalog_covers_the_required_cases() {
    let specs = catalog();
    let has = |pred: &dyn Fn(&FixtureSpec) -> bool, what: &str| {
        assert!(specs.iter().any(pred), "no fixture with {what}");
    };
    let any_section = |pattern: DrumPattern| {
        move |s: &FixtureSpec| s.sections.iter().any(|sec| sec.drums == pattern)
    };
    has(
        &|s| {
            s.sections
                .iter()
                .all(|sec| sec.drums == DrumPattern::KickOnly)
        },
        "kick only throughout",
    );
    has(
        &|s| {
            s.sections.first().map(|f| f.drums) == Some(DrumPattern::KickOnly)
                && s.sections.last().map(|f| f.drums) == Some(DrumPattern::KickOnly)
                && s.sections.len() > 2
        },
        "kick-only intro and outro around a body",
    );
    has(&|s| s.kick.click && s.kick.attack_ms < 1.0, "sharp kick");
    has(&|s| !s.kick.click && s.kick.attack_ms >= 10.0, "soft kick");
    has(
        &|s| s.sections.first().map(|f| f.drums) == Some(DrumPattern::None),
        "beatless intro",
    );
    has(&any_section(DrumPattern::HipHop), "hip-hop syncopation");
    has(&any_section(DrumPattern::Dembow), "dembow");
    has(&any_section(DrumPattern::HalfTime), "half-time section");
    has(&|s| s.swing.ratio > 0.55, "swing");
    has(
        &|s| {
            s.tempo
                .changes
                .iter()
                .any(|c| c.over_bars == 0 && c.at_bar > 1)
        },
        "mid-track tempo step",
    );
    has(
        &|s| s.tempo.changes.iter().any(|c| c.over_bars > 0),
        "linear tempo drift",
    );
    has(&|s| s.tempo.wobble.is_some(), "tempo wobble");
    has(
        &|s| s.sections.iter().any(|sec| sec.bars == 4),
        "4-bar section",
    );
    has(&|s| s.sections.iter().any(|sec| sec.bars == 2), "2-bar tag");
    has(&|s| s.pickup_beats > 0, "pickup before bar 1");
    has(&|s| s.beats_per_bar == 3, "3/4 meter");
    has(
        &|s| s.lead_silence_s > 0.0 && s.tail_silence_s > 1.0,
        "silence padding",
    );
    has(&|s| s.key.is_none() && s.sections.len() > 1, "atonal track");
    has(&|s| s.sample_rate_hz == 48_000, "48 kHz file");
    has(&|s| s.level_db <= -15.0, "quiet master");
    has(
        &|s| (s.tempo.start_bpm - 85.0).abs() < 1e-9,
        "85 BPM half of the 170 pair",
    );
    has(
        &|s| (s.tempo.start_bpm - 170.0).abs() < 1e-9,
        "170 BPM double of the 85 pair",
    );
    let keys: HashSet<_> = specs
        .iter()
        .filter(|s| s.name.starts_with("key_"))
        .filter_map(|s| s.key)
        .collect();
    assert_eq!(keys.len(), 24, "key suite must cover all 24 keys");
}

#[test]
fn ground_truth_is_consistent_with_the_audio() {
    for r in all_rendered() {
        let t = &r.truth;
        let spec = &t.spec;
        let name = &t.name;
        let sr = f64::from(t.sample_rate_hz);

        // Length and level.
        assert_eq!(r.left.len(), r.right.len(), "{name}");
        assert!(
            (r.left.len() as f64 / sr - t.duration_s).abs() < 1e-9,
            "{name}"
        );
        let peak = r
            .left
            .iter()
            .chain(&r.right)
            .fold(0.0f32, |m, s| m.max(s.abs()));
        let target = 10f32.powf((-1.0 + spec.level_db) / 20.0);
        assert!(
            (peak - target).abs() < 1e-5,
            "{name}: peak {peak} vs {target}"
        );
        assert_eq!(peak, t.peak, "{name}");

        // Silence before the first event and after the end fade.
        let start = (t.audio_start_s * sr).round() as usize;
        assert!(r.left[..start].iter().all(|&s| s == 0.0), "{name}");
        assert!(
            (0.0..0.01).contains(&(t.audio_start_s - spec.lead_silence_s)),
            "{name}: audio starts at {} with {} s lead silence",
            t.audio_start_s,
            spec.lead_silence_s
        );
        let end = (t.audio_end_s * sr).round() as usize;
        assert!(r.left[end..].iter().all(|&s| s == 0.0), "{name}");
        assert!(r.right[end..].iter().all(|&s| s == 0.0), "{name}");

        // Beats: strictly increasing, contiguous bar/beat numbering, no gaps.
        let bpb = t.beats_per_bar;
        let total_bars: u32 = spec.sections.iter().map(|s| s.bars).sum();
        assert_eq!(
            t.beats.len(),
            usize::from(spec.pickup_beats) + (total_bars * u32::from(bpb)) as usize,
            "{name}"
        );
        for pair in t.beats.windows(2) {
            assert!(pair[1].time_s > pair[0].time_s, "{name}");
            let (a, b) = (pair[0], pair[1]);
            if a.beat_in_bar == bpb {
                assert_eq!((b.bar, b.beat_in_bar), (a.bar + 1, 1), "{name}");
            } else {
                assert_eq!((b.bar, b.beat_in_bar), (a.bar, a.beat_in_bar + 1), "{name}");
            }
        }
        let first = t.beats[0];
        if spec.pickup_beats > 0 {
            assert_eq!(first.bar, 0, "{name}");
            assert_eq!(first.beat_in_bar, bpb - spec.pickup_beats + 1, "{name}");
        } else {
            assert_eq!((first.bar, first.beat_in_bar), (1, 1), "{name}");
        }
        assert!((first.time_s - spec.lead_silence_s).abs() < 1e-12, "{name}");

        // Sections: contiguous, start on downbeats, cover every bar.
        assert_eq!(t.sections.len(), spec.sections.len(), "{name}");
        let mut bar = 1;
        for (sec, sec_spec) in t.sections.iter().zip(&spec.sections) {
            assert_eq!(sec.start_bar, bar, "{name}");
            assert_eq!(sec.bars, sec_spec.bars, "{name}");
            let downbeat = t
                .beats
                .iter()
                .find(|b| b.bar == bar && b.beat_in_bar == 1)
                .expect("section starts on a downbeat");
            assert_eq!(downbeat.time_s, sec.start_s, "{name}");
            bar += sec_spec.bars as i32;
        }
        assert_eq!(
            t.boundary_bars,
            t.sections.iter().map(|s| s.start_bar).collect::<Vec<_>>()
        );
        assert!(
            (t.sections.last().unwrap().end_s - t.music_end_s).abs() < 1e-9,
            "{name}"
        );

        // Kick flags match the drum pattern of each section.
        for sec in &t.sections {
            let beats_in = t
                .beats
                .iter()
                .filter(|b| b.bar >= sec.start_bar && b.bar < sec.start_bar + sec.bars as i32);
            if !sec.has_kick {
                assert!(
                    beats_in.clone().all(|b| !b.kick),
                    "{name}: kick in a kickless section"
                );
            }
            if !sec.has_beat {
                assert!(
                    beats_in.clone().all(|b| !b.percussive_onset),
                    "{name}: onset in a beatless section"
                );
            }
        }
    }
}

#[test]
fn constant_tempo_fixtures_have_exact_beat_periods() {
    for r in all_rendered() {
        let spec = &r.truth.spec;
        if !spec.tempo.changes.is_empty() || spec.tempo.wobble.is_some() {
            continue;
        }
        for b in &r.truth.beats {
            assert!((b.bpm - spec.tempo.start_bpm).abs() < 1e-6, "{}", spec.name);
        }
    }
}

#[test]
fn tempo_change_and_drift_follow_the_map() {
    let r = render(&find("tempo_change_120_128").unwrap());
    for b in &r.truth.beats {
        let want = if b.bar >= 17 { 128.0 } else { 120.0 };
        assert!((b.bpm - want).abs() < 1e-6, "bar {}: {}", b.bar, b.bpm);
    }
    let r = render(&find("drift_linear_122_126").unwrap());
    let first = r.truth.beats.first().unwrap().bpm;
    let last = r.truth.beats.last().unwrap().bpm;
    assert!(
        (first - 122.0).abs() < 1e-6 && (last - 126.0).abs() < 0.1,
        "{first} {last}"
    );
}

#[test]
fn sharp_and_soft_kick_twins_share_their_grid() {
    let sharp = render(&find("kick_sharp_126").unwrap());
    let soft = render(&find("kick_soft_126").unwrap());
    assert_eq!(sharp.truth.beats, soft.truth.beats);
    assert_ne!(sharp.left, soft.left);
}

#[test]
fn beatless_intro_still_has_a_continuous_grid() {
    let r = render(&find("beatless_intro_124").unwrap());
    let intro = &r.truth.sections[0];
    assert_eq!(intro.role, SectionRole::Intro);
    assert!(!intro.has_beat);
    let intro_beats = r.truth.beats.iter().filter(|b| b.bar < 17).count();
    assert_eq!(intro_beats, 64);
}

#[test]
fn rendering_is_deterministic() {
    for name in ["house_124_am", "swing_96", "irregular_structure_124"] {
        let spec = find(name).unwrap();
        assert_eq!(render(&spec), render(&spec), "{name}");
    }
}

#[test]
fn written_files_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let rendered = render(&find("key_08a_am").unwrap());
    let path =
        dj_fixtures::write_fixture(dir.path(), &rendered, dj_fixtures::WavFormat::Float32).unwrap();
    let mut reader = hound::WavReader::open(&path).unwrap();
    assert_eq!(reader.spec().sample_rate, rendered.truth.sample_rate_hz);
    let samples: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
    let left: Vec<f32> = samples.iter().step_by(2).copied().collect();
    assert_eq!(left, rendered.left);
    let truth_text = std::fs::read_to_string(dir.path().join("key_08a_am.truth.json")).unwrap();
    let truth: dj_fixtures::GroundTruth = serde_json::from_str(&truth_text).unwrap();
    assert_eq!(truth, rendered.truth);
}

mod songs {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use dj_core::stems::Stem;
    use dj_fixtures::{IntroKind, Rendered, Vocal, render, songs};

    fn rms_db(x: &[f32]) -> f64 {
        let p: f64 =
            x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len().max(1) as f64;
        10.0 * (p + 1e-20).log10()
    }

    fn span(r: &Rendered, ch: &[f32], from: f64, to: f64) -> Vec<f32> {
        let sr = f64::from(r.truth.sample_rate_hz);
        let (a, b) = ((from * sr) as usize, ((to * sr) as usize).min(ch.len()));
        ch[a.min(b)..b].to_vec()
    }

    #[test]
    fn stems_sum_to_the_mix() {
        for spec in songs()
            .iter()
            .chain(dj_fixtures::find("house_124_am").iter())
        {
            let r = render(spec);
            assert_eq!(r.stems.stems.len(), 4);
            for (ch, mix) in [(0usize, &r.left), (1, &r.right)] {
                let mut residual = mix.clone();
                for (_, chans) in &r.stems.stems {
                    for (i, v) in chans[ch].iter().enumerate() {
                        residual[i] -= v;
                    }
                }
                let error = rms_db(&residual) - rms_db(mix);
                assert!(
                    error < -60.0,
                    "{}: stems miss the mix by {error:.1} dB",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn vocal_lines_sit_in_sung_sections_and_the_vocal_stem_is_silent_between_them() {
        for spec in songs() {
            let r = render(&spec);
            let sung: Vec<_> = r
                .truth
                .sections
                .iter()
                .filter(|s| s.vocal != Vocal::None)
                .collect();
            assert!(!sung.is_empty(), "{} has vocals", spec.name);
            assert!(!r.truth.vocal_lines.is_empty(), "{}", spec.name);
            for line in &r.truth.vocal_lines {
                assert!(line.end_s > line.start_s);
                assert!(
                    sung.iter()
                        .any(|s| line.start_s >= s.start_s - 1e-6 && line.start_s < s.end_s),
                    "{}: a line at {:.1} s outside a sung section",
                    spec.name,
                    line.start_s
                );
            }
            let vocals = &r.stems.get(Stem::Vocals).unwrap()[0];
            let inside: f64 = r
                .truth
                .vocal_lines
                .iter()
                .map(|l| l.end_s - l.start_s)
                .sum();
            assert!(inside > 10.0, "{}: {inside:.1} s sung", spec.name);
            // Between lines (allowing for release tails) the vocal stem is silent.
            for w in r.truth.vocal_lines.windows(2) {
                let (from, to) = (w[0].end_s + 0.1, w[1].start_s - 0.01);
                if to - from > 0.2 {
                    let gap = span(&r, vocals, from, to);
                    assert!(
                        gap.iter().all(|v| v.abs() < 1e-6),
                        "{}: vocal sound between lines at {from:.1}",
                        spec.name
                    );
                }
            }
        }
    }

    #[test]
    fn fade_outs_fall_and_cold_endings_do_not() {
        for spec in songs() {
            let r = render(&spec);
            let t = &r.truth;
            let end = t.music_end_s;
            let last = rms_db(&span(&r, &r.left, end - 1.5, end - 0.2));
            // A cold ending keeps its last section's level to the end; a fade falls from the
            // music before it.
            let last_section = t.sections.last().unwrap();
            let body = match t.fade_out_start_s {
                Some(start) => rms_db(&span(&r, &r.left, start - 10.0, start)),
                None => rms_db(&span(
                    &r,
                    &r.left,
                    last_section.start_s,
                    last_section.start_s + 3.0,
                )),
            };
            match t.fade_out_start_s {
                Some(start) => {
                    assert!((end - start - spec.fade_out_s).abs() < 1e-6);
                    assert!(
                        body - last > 25.0,
                        "{}: fade fell only {:.1} dB",
                        spec.name,
                        body - last
                    );
                }
                None => assert!(
                    body - last < 12.0,
                    "{}: cold ending fell {:.1} dB",
                    spec.name,
                    body - last
                ),
            }
        }
    }

    #[test]
    fn intros_are_what_they_claim() {
        let kind = |name: &str| render(&dj_fixtures::find(name).unwrap()).truth.intro_kind;
        assert_eq!(kind("pop_fade_100"), IntroKind::Beatless);
        assert_eq!(kind("rnb_halftime_70"), IntroKind::VocalFirst);
        assert_eq!(kind("edm_drop_128"), IntroKind::DrumsOnly);
        assert_eq!(kind("pop_hook_first_118"), IntroKind::VocalFirst);
        assert_eq!(kind("ballad_beatless_76"), IntroKind::Beatless);
        assert_eq!(kind("hiphop_cold_90"), IntroKind::FullBand);
        assert_eq!(kind("house_124_am"), IntroKind::DrumsOnly);
    }
}

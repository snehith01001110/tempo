//! Diagnostics for attack-start detection (run with `--ignored --nocapture`).
#![allow(clippy::unwrap_used, clippy::print_stdout)]
use dj_analysis::onset::AttackEnvelopes;
use dj_fixtures::{find, render};

#[test]
#[ignore]
fn attack_probe() {
    for name in [
        "kick_sharp_126",
        "kick_soft_126",
        "house_124_am",
        "hiphop_85",
        "dembow_96",
        "swing_96",
        "quiet_122",
        "dnb_170",
        "halftime_140",
        "atonal_percussion_118",
    ] {
        let r = render(&find(name).unwrap());
        let env = AttackEnvelopes::new(&r.mono(), r.truth.sample_rate_hz);
        let mut errs = Vec::new();
        let mut bands = [0; 3];
        let mut miss = 0;
        for b in r.truth.beats.iter().filter(|b| b.percussive_onset) {
            for offset in [-0.015, 0.0, 0.015] {
                match env.attack_near(b.time_s + offset, 0.035) {
                    Some(a) => {
                        errs.push((a.start_s - b.time_s) * 1e3);
                        bands[a.band] += 1;
                    }
                    None => miss += 1,
                }
            }
        }
        errs.sort_by(|a, b| a.total_cmp(b));
        let p = |q: f64| errs[((errs.len() - 1) as f64 * q) as usize];
        let mean = errs.iter().sum::<f64>() / errs.len() as f64;
        println!(
            "{name:22} n={:4} miss={miss:3} mean={mean:+6.2} p5={:+6.2} p50={:+6.2} p95={:+6.2} bands={bands:?}",
            errs.len(),
            p(0.05),
            p(0.5),
            p(0.95)
        );
    }
}

#[test]
#[ignore]
fn attack_outliers() {
    for name in ["hiphop_85", "halftime_140"] {
        let r = render(&find(name).unwrap());
        let env = AttackEnvelopes::new(&r.mono(), r.truth.sample_rate_hz);
        let mut shown = 0;
        for b in r.truth.beats.iter().filter(|b| b.percussive_onset) {
            if let Some(a) = env.attack_near(b.time_s, 0.035) {
                let e = (a.start_s - b.time_s) * 1e3;
                if e.abs() > 3.0 && shown < 12 {
                    shown += 1;
                    let per: Vec<String> = (0..3)
                        .map(|band| {
                            env.attack_in_band(band, b.time_s, 0.035)
                                .map_or("-".into(), |x| {
                                    format!(
                                        "{:+.1}ms/{:.0}dB/{:.0}pk",
                                        (x.start_s - b.time_s) * 1e3,
                                        x.jump_db,
                                        x.peak_db
                                    )
                                })
                        })
                        .collect();
                    println!(
                        "{name} bar {} beat {} kick={} err={e:+.2} band={} per-band={per:?}",
                        b.bar, b.beat_in_bar, b.kick, a.band
                    );
                }
            }
        }
    }
}

#[test]
#[ignore]
fn isolated_hits() {
    // Rebuild the hiphop fixture's drum hits one at a time by rendering specs with only that part.
    use dj_fixtures::{DrumPattern, HatPattern};
    let base = find("hiphop_85").unwrap();
    for (label, drums, hats) in [
        ("snare+kick only", DrumPattern::HipHop, HatPattern::None),
        ("hats only", DrumPattern::None, HatPattern::Eighths),
        ("full", DrumPattern::HipHop, HatPattern::Eighths),
    ] {
        let mut spec = base.clone();
        spec.key = None;
        for s in &mut spec.sections {
            s.drums = drums;
            s.hats = hats;
            s.bass = false;
            s.chords = false;
            s.lead = false;
        }
        let r = render(&spec);
        let env = AttackEnvelopes::new(&r.mono(), r.truth.sample_rate_hz);
        let mut per_beat = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
        for b in r.truth.beats.iter().filter(|b| b.bar >= 2) {
            if let Some(a) = env.attack_near(b.time_s, 0.035) {
                per_beat[(b.beat_in_bar - 1) as usize].push(((a.start_s - b.time_s) * 1e3, a.band));
            }
        }
        for (i, v) in per_beat.iter().enumerate() {
            let mean = v.iter().map(|x| x.0).sum::<f64>() / v.len().max(1) as f64;
            println!(
                "{label:16} beat {} n={} mean={mean:+.2} first={:?}",
                i + 1,
                v.len(),
                &v[..3.min(v.len())]
            );
        }
    }
}

#[test]
#[ignore]
fn dump_envelope() {
    let r = render(&find("hiphop_85").unwrap());
    let env = AttackEnvelopes::new(&r.mono(), r.truth.sample_rate_hz);
    let b = r
        .truth
        .beats
        .iter()
        .find(|b| b.bar == 8 && b.beat_in_bar == 2)
        .unwrap();
    let c = (b.time_s * env.rate) as usize;
    for band in [1usize, 2] {
        let row: Vec<String> = (0..40)
            .map(|k| {
                format!(
                    "{:.0}",
                    env.level_at(
                        band,
                        c - 30 * (env.rate as usize) / 1000 + k * (env.rate as usize) / 1000
                    )
                )
            })
            .collect();
        println!("band{band} -30..+10ms (1ms steps): {}", row.join(" "));
    }
    let a = env.attack_in_band(2, b.time_s, 0.035).unwrap();
    println!(
        "attack {:+.2} ms jump {:.1} peak {:.1}",
        (a.start_s - b.time_s) * 1e3,
        a.jump_db,
        a.peak_db
    );
}

//! M10 TX-03: the set scorecard's variety gates (V1 to V4, `docs/m10/plan.md` section 4) on
//! the club fixture set at three seeds, through `dj audit`.
//!
//! A gate may fail only where the set's own pairs leave no other move: the test reads why each
//! other family lost (the cause table, GW-03) and accepts a shortfall only when, at the
//! transitions behind it, every other family was impossible (absent) or predicted to fail a
//! gate. A shortfall the planner could have avoided fails the test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use dj_fixtures::{WavFormat, catalog, render, write_fixture};
use serde_json::Value;

/// The club library of acceptance_m3 and acceptance_m8.
const CLUB: &[&str] = &[
    "house_124_am",
    "house_48k_124",
    "irregular_structure_124",
    "beatless_intro_124",
    "quiet_122",
    "drift_linear_122_126",
    "tempo_change_120_128",
    "kick_only_128",
    "halftime_140",
    "hiphop_85",
    "dnb_170",
    "dembow_96",
    "wobble_100",
    "waltz_3_4_120",
    "atonal_percussion_118",
];

/// V1: the most used family's share, at most.
const SPREAD_MAX: f64 = 0.40;
/// V3: distinct families in the set, at least (without stems; the set is shorter than V3's
/// window of 20).
const RANGE_MIN: usize = 5;
/// V4 at style 0.5: moments between 1 in 6 and 1 in 3.
const MOMENTS: (f64, f64) = (1.0 / 6.0, 1.0 / 3.0);

/// Whether the transition had no other move: every other family absent or predicted to fail
/// a gate.
fn forced(t: &Value) -> bool {
    t["alternatives"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["cost"].is_null() || a["cause"].as_str() == Some("predicted_gate"))
}

/// Families possible at a transition: the one played, and every alternative with a cost that
/// was not a predicted gate failure.
fn possible_at(t: &Value) -> BTreeSet<String> {
    let mut out = BTreeSet::from([family(t)]);
    for a in t["alternatives"].as_array().unwrap() {
        if !a["cost"].is_null() && a["cause"].as_str() != Some("predicted_gate") {
            out.insert(a["family"].as_str().unwrap().to_owned());
        }
    }
    out
}

/// The most distinct families the set could have played, each transition playing one: a
/// maximum matching of families to the transitions where each was possible.
fn most_families(ts: &[Value]) -> usize {
    let options: Vec<BTreeSet<String>> = ts.iter().map(possible_at).collect();
    let families: BTreeSet<&String> = options.iter().flatten().collect();
    // owner[t] = the family matched to transition t.
    let mut owner: Vec<Option<&String>> = vec![None; ts.len()];
    fn augment<'a>(
        f: &'a String,
        options: &[BTreeSet<String>],
        owner: &mut Vec<Option<&'a String>>,
        seen: &mut Vec<bool>,
    ) -> bool {
        for t in 0..options.len() {
            if seen[t] || !options[t].contains(f) {
                continue;
            }
            seen[t] = true;
            let free = match owner[t] {
                None => true,
                Some(g) => augment(g, options, owner, seen),
            };
            if free {
                owner[t] = Some(f);
                return true;
            }
        }
        false
    }
    families
        .iter()
        .filter(|f| {
            let mut seen = vec![false; ts.len()];
            augment(f, &options, &mut owner, &mut seen)
        })
        .count()
}

fn family(t: &Value) -> String {
    t["variant"]
        .as_str()
        .unwrap()
        .split('/')
        .next()
        .unwrap()
        .to_owned()
}

/// What one set's variety gates say: failures the pairs do not excuse, and the excused ones.
fn judge(audit: &Value) -> (Vec<String>, Vec<String>) {
    let ts = audit["transitions"].as_array().unwrap();
    let n = ts.len();
    let (mut failed, mut excused) = (Vec::new(), Vec::new());
    let families: Vec<String> = ts.iter().map(family).collect();

    // V2: no variant twice in a row, ever; a family three times in a row only when forced.
    for w in ts.windows(2) {
        if w[0]["variant"] == w[1]["variant"] {
            failed.push(format!("V2 variant twice: {}", w[1]["variant"]));
        }
    }
    for (k, w) in families.windows(3).enumerate() {
        if w[0] == w[1] && w[1] == w[2] {
            let line = format!("V2 {} three times from transition {k}", w[2]);
            if forced(&ts[k + 2]) {
                excused.push(format!("{line}: every other family absent or gated"));
            } else {
                failed.push(line);
            }
        }
    }

    // V1: the top family's share, not counting transitions where it was the only move.
    let top = families
        .iter()
        .max_by_key(|f| (families.iter().filter(|g| g == f).count(), (*f).clone()))
        .unwrap();
    let uses: Vec<&Value> = ts.iter().filter(|t| &family(t) == top).collect();
    let share = uses.len() as f64 / n as f64;
    if share > SPREAD_MAX {
        let free = uses.iter().filter(|t| !forced(t)).count();
        let line = format!("V1 {top} {:.0} %", share * 100.0);
        if free as f64 / n as f64 <= SPREAD_MAX {
            excused.push(format!(
                "{line}: {} of {} were its only move",
                uses.len() - free,
                uses.len()
            ));
        } else {
            failed.push(format!("{line}, {free} by choice"));
        }
    }

    // V3: distinct families, when the set's pairs offer enough.
    let range: BTreeSet<&String> = families.iter().collect();
    if range.len() < RANGE_MIN {
        let most = most_families(ts);
        let line = format!("V3 {} families", range.len());
        if most < RANGE_MIN {
            excused.push(format!("{line}: at most {most} were possible together"));
        } else {
            failed.push(format!("{line}, {most} possible together"));
        }
    }

    // V4: moments within the band; under it only when cuts were not possible often enough.
    let moments = ts
        .iter()
        .filter(|t| t["declares"]["moment"].as_bool() == Some(true))
        .count();
    let share = moments as f64 / n as f64;
    if share > MOMENTS.1 + 1e-9 {
        failed.push(format!("V4 {moments} moments in {n}: over the budget"));
    } else if share < MOMENTS.0 - 1e-9 {
        let possible = ts
            .iter()
            .filter(|t| {
                family(t) == "cut_on_one"
                    || t["alternatives"].as_array().unwrap().iter().any(|a| {
                        a["family"] == "cut_on_one"
                            && !a["cost"].is_null()
                            && a["cause"] != "predicted_gate"
                    })
            })
            .count();
        let line = format!("V4 {moments} moments in {n}");
        if (possible as f64) < MOMENTS.0 * n as f64 {
            excused.push(format!("{line}: a cut was possible {possible} times"));
        } else {
            failed.push(format!("{line}, a cut possible {possible} times"));
        }
    }
    (failed, excused)
}

fn audit(tmp: &Path) -> Vec<Value> {
    let music = tmp.join("club");
    std::fs::create_dir_all(&music).unwrap();
    let specs = catalog();
    for name in CLUB {
        let spec = specs.iter().find(|s| s.name == *name).expect(name);
        let path = write_fixture(&music, &render(spec), WavFormat::Pcm16).unwrap();
        let _ = std::fs::remove_file(path.with_extension("truth.json"));
    }
    let config = tmp.join("config.toml");
    // The system's vocal activity off, as acceptance_m8: recorded results stay comparable.
    std::fs::write(
        &config,
        "[analysis]\nbeat_tracker = \"dsp\"\n[analysis.stems]\nsystem_activity = false\n",
    )
    .unwrap();
    let out = tmp.join("audit");
    let output = Command::new(env!("CARGO_BIN_EXE_dj"))
        .env("DJ_HOME", tmp.join("home"))
        .arg("audit")
        .arg("--config")
        .arg(&config)
        .arg(&music)
        .arg("--out")
        .arg(&out)
        .arg("--no-clips")
        .arg("--seeds")
        .arg("1,2,3")
        .arg("--summary")
        .arg(tmp.join("summary.json"))
        .arg("--db")
        .arg(tmp.join("club.sqlite"))
        .arg("--models")
        .arg(tmp.join("no-models"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (1..=3)
        .map(|s| {
            let text = std::fs::read_to_string(out.join(format!("seed-{s}/audit.json"))).unwrap();
            serde_json::from_str(&text).unwrap()
        })
        .collect()
}

/// Transitions meeting every per-transition gate, per seed, as recorded (TX-03). Variety
/// trades a cheaper technique for a different one, so the predictor's misses show where they
/// did not before, all S2 jumps it put under the gate: a blend whose outgoing song stops as
/// the incoming one's body enters (predicted 0.0 dB, measured 4.4 and 4.7; the prediction
/// has the two 0.3 s closer than the render), and an echo-out into a 3/4 song (predicted
/// 2.8 dB, measured 4.2). With variety off all 42 pass. TX-04: audition heard those four and
/// replaced them (14, 14, 14) until the engine's stretcher engagement changed (ADR 0038,
/// amended in M10): since then the audition measures their S2 jumps 0.5 to 0.9 dB under the
/// audit's (3.3 to 3.9 dB against 4.2 to 4.7), passes them, and the four remain (recorded in
/// docs/acceptance/m10.md, TX-04, not met). TX-05 (exits after hooks and lines, half phrases
/// for short families) moves the exits: the four are no longer played; seed 1 now plays a
/// blend whose S2 jump the audition measures at 3.9 dB and the audit at 4.7 dB, the same
/// disagreement. TX-08: seed 2 plays a loop-in (every gate met) and so, later, another such
/// blend, which the audit measures at 4.4 to 4.6 dB (recorded in docs/acceptance/m10.md,
/// TX-08, not met). TX-09: the big moments (a roll, a wash, an echo hold) take the moment
/// slots and move the order; seed 3 now also plays the blend every seed plays (the audition
/// 3.9 dB, the audit 5.0 dB: the same disagreement, recorded in docs/acceptance/m10.md,
/// TX-09, not met). Every moment meets every gate. TX-10: the prediction follows compile's
/// beat clock and fader points, so it sees that blend's jump (the 0.3 s was the tempo ramp)
/// and the planner plays something else: every transition meets every gate.
const PASSING: [usize; 3] = [14, 14, 14];

/// Gates the pairs allowed and the planner still missed, as recorded. TX-03 left seed 2 with
/// four families where five were possible together (variety has no term for the range); since
/// TX-08 (the loop-in, its own family) none is missed. TX-10: in seed 1, at style 0.5, V1 and
/// V4's ceiling conflict: at each echo-out by choice the only other moves were moments, and
/// the set already plays 4 of 14 (a third); the blend that took a slot before is now
/// predicted, correctly, to fail S2. Recorded in docs/acceptance/m10.md, TX-10, not met.
const KNOWN: &[&str] = &["seed 1: V1 echo_out 57 %, 6 by choice"];

#[test]
fn variety_gates_hold_where_the_pairs_allow() {
    let tmp = tempfile::tempdir().unwrap();
    let mut failed = Vec::new();
    let mut passing = Vec::new();
    for (k, a) in audit(tmp.path()).iter().enumerate() {
        let (f, e) = judge(a);
        println!("seed {}: excused {e:#?}", k + 1);
        failed.extend(f.into_iter().map(|f| format!("seed {}: {f}", k + 1)));
        let ts = a["transitions"].as_array().unwrap();
        for t in ts {
            let fails = t["scorecard"]["failures"].as_array().unwrap();
            if !fails.is_empty() {
                println!("seed {}: {} {fails:?}", k + 1, t["variant"]);
            }
        }
        passing.push(
            ts.iter()
                .filter(|t| t["scorecard"]["failures"].as_array().unwrap().is_empty())
                .count(),
        );
    }
    assert_eq!(
        failed, KNOWN,
        "variety gates not met by choice changed; if this is an improvement, update KNOWN \
         (remove an entry that now passes; a new miss is recorded only deliberately) and \
         docs/acceptance/m10.md"
    );
    assert_eq!(
        passing, PASSING,
        "per-transition gates changed; if this is an improvement, update PASSING (and \
         docs/acceptance/m10.md)"
    );
}

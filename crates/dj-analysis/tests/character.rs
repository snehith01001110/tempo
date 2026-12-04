//! The sound character (AN-06) on fixtures: the same audio gives the same numbers, and songs of
//! different idioms are farther apart than songs of one idiom in different keys.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

mod support;

use dj_core::character::{CharacterScale, SoundCharacter};
use dj_core::config::BeatTrackerChoice;
use dj_fixtures::{find, render};

/// Fixtures of distinct idioms: each has its own drum pattern, hats or meter. One band song with
/// a backbeat and eighth hats stands for that idiom (`pop_fade_100`); `rock_live_drift_120` is
/// the same pattern at another tempo, and so is the key suite below.
const IDIOMS: &[&str] = &[
    "ballad_beatless_76",
    "dembow_96",
    "dnb_170",
    "edm_drop_128",
    "hiphop_85",
    "house_124_am",
    "pop_fade_100",
    "rnb_halftime_70",
    "swing_96",
    "trap_140",
    "waltz_3_4_120",
];

/// One idiom in different keys: the key suite (one arrangement, 24 keys).
const KEYS: &[&str] = &[
    "key_01a_abm",
    "key_03b_cs",
    "key_05a_cm",
    "key_06b_bb",
    "key_08a_am",
    "key_08b_c",
    "key_10a_bm",
    "key_12b_e",
];

fn character(analyzer: &mut dj_analysis::Analyzer, name: &str) -> SoundCharacter {
    let a = support::analyze(analyzer, &render(&find(name).unwrap()));
    a.character.expect("a character")
}

#[test]
fn the_same_audio_gives_the_same_character() {
    let mut analyzer = support::analyzer(false, BeatTrackerChoice::Dsp);
    for name in ["house_124_am", "ballad_beatless_76", "swing_96"] {
        let a = character(&mut analyzer, name);
        let b = character(&mut analyzer, name);
        let bits = |c: &SoundCharacter| c.values().map(|v| v.map(f32::to_bits));
        assert_eq!(bits(&a), bits(&b), "{name}");
        // Measured, except the vocals (unknown until a set's start).
        assert_eq!(a.vocal_share, None, "{name}");
        assert!(a.energy.is_some() && a.tonalness.is_some(), "{name}");
    }
}

#[test]
fn idioms_are_farther_apart_than_keys() {
    let mut analyzer = support::analyzer(false, BeatTrackerChoice::Dsp);
    let idioms: Vec<(&str, SoundCharacter)> = IDIOMS
        .iter()
        .map(|n| (*n, character(&mut analyzer, n)))
        .collect();
    let keys: Vec<(&str, SoundCharacter)> = KEYS
        .iter()
        .map(|n| (*n, character(&mut analyzer, n)))
        .collect();
    // Scaled across the library these songs make.
    let scale = CharacterScale::of(idioms.iter().chain(&keys).map(|(_, c)| c));
    let pairs = |set: &[(&str, SoundCharacter)]| {
        let mut out = Vec::new();
        for (i, (a, ca)) in set.iter().enumerate() {
            for (b, cb) in &set[i + 1..] {
                out.push((scale.distance(ca, cb).unwrap(), format!("{a} / {b}")));
            }
        }
        out.sort_by(|x, y| x.0.total_cmp(&y.0));
        out
    };
    let within = pairs(&keys);
    let across = pairs(&idioms);
    let (far_key, far_key_pair) = within.last().unwrap();
    let (near_idiom, near_idiom_pair) = &across[0];
    println!(
        "one idiom in {} keys: farthest {far_key:.2} ({far_key_pair}); {} idioms: nearest \
         {near_idiom:.2} ({near_idiom_pair}), median {:.2}",
        KEYS.len(),
        IDIOMS.len(),
        across[across.len() / 2].0
    );
    assert!(
        near_idiom > far_key,
        "two idioms ({near_idiom_pair}, {near_idiom:.2}) are no farther apart than one idiom in \
         two keys ({far_key_pair}, {far_key:.2})"
    );
}

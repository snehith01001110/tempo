//! The fixture catalog.
//!
//! Policy: fixtures describe music as it exists. They are never changed to make an analyzer
//! pass; if an analyzer fails a realistic fixture, the analyzer is what gets fixed.

use dj_core::analysis::SectionRole::{High, Intro, Low, Outro};
use dj_core::music::{Key, Mode, PitchClass};

use crate::spec::{
    DrumPattern as D, FixtureSpec, HatPattern as H, KickSound, Part, SectionSpec, Swing,
    TempoChange, TempoMap, Vocal, Wobble, section,
};

/// Every fixture, in a stable order.
pub fn catalog() -> Vec<FixtureSpec> {
    let mut all = vec![
        house_124_am(),
        kick_only_128(),
        kick_attack("kick_sharp_126", KickSound::SHARP),
        kick_attack("kick_soft_126", KickSound::SOFT),
        drift_linear(),
        wobble_100(),
        tempo_change(),
        halftime_140(),
        hiphop_85(),
        dnb_170(),
        swing_96(),
        dembow_96(),
        beatless_intro_124(),
        waltz_120(),
        irregular_structure_124(),
        silence_padded_124(),
        atonal_percussion_118(),
        quiet_122(),
        house_48k_124(),
    ];
    all.extend(songs());
    all.extend(key_suite());
    all
}

/// Songs shaped like real records rather than club tracks (M8): vocals most of the time,
/// short or sparse intros, fade-outs, cold endings, hooks first, half-time feels. Mixing
/// these well is what open-format DJing needs; the club fixtures above cannot show it.
pub fn songs() -> Vec<FixtureSpec> {
    vec![
        pop_fade_100(),
        hiphop_cold_90(),
        rnb_halftime_70(),
        edm_drop_128(),
        pop_hook_first_118(),
        trap_140(),
        rock_live_drift_120(),
        ballad_beatless_76(),
    ]
}

/// A verse: drums, bass, chords and rhythmic vocal lines.
fn verse(bars: u32, energy: f32, drums: D, hats: H) -> SectionSpec {
    section(bars, Low, energy, drums, hats, true, true, false)
        .sung(Vocal::Verse)
        .as_part(Part::Verse)
}

/// A hook: everything, with long sung notes.
fn hook(bars: u32, energy: f32, drums: D, hats: H) -> SectionSpec {
    section(bars, High, energy, drums, hats, true, true, true)
        .sung(Vocal::Hook)
        .as_part(Part::Hook)
}

fn pop_fade_100() -> FixtureSpec {
    FixtureSpec {
        fade_out_s: 12.0,
        ..base(
            "pop_fade_100",
            "Pop record: 2-bar chord intro, verse/hook/verse/hook/bridge/hook, vocals most of the time, and a 12 s recorded fade-out. Leaving from the fade-out or entering on the sparse intro leaves a hole.",
            101,
            100.0,
            key(0, Mode::Major),
            vec![
                section(2, Intro, 0.25, D::None, H::None, false, true, false).as_part(Part::Intro),
                verse(8, 0.5, D::Backbeat, H::Eighths),
                hook(8, 0.85, D::Backbeat, H::Eighths),
                verse(8, 0.5, D::Backbeat, H::Eighths),
                hook(8, 0.85, D::Backbeat, H::Eighths),
                section(4, Low, 0.45, D::HalfTime, H::None, true, true, false)
                    .sung(Vocal::Hook)
                    .as_part(Part::Bridge),
                hook(8, 0.9, D::Backbeat, H::Eighths),
                hook(4, 0.9, D::Backbeat, H::Eighths),
            ],
        )
    }
}

fn hiphop_cold_90() -> FixtureSpec {
    base(
        "hiphop_cold_90",
        "Hip-hop: 4-bar beat intro, 16-bar verses with the vocal throughout, hooks, and a cold ending on a hit (no fade).",
        102,
        90.0,
        key(9, Mode::Minor),
        vec![
            section(4, Intro, 0.45, D::HipHop, H::Eighths, true, false, false).as_part(Part::Intro),
            verse(16, 0.55, D::HipHop, H::Eighths),
            hook(8, 0.8, D::HipHop, H::Eighths),
            verse(16, 0.55, D::HipHop, H::Eighths),
            hook(8, 0.8, D::HipHop, H::Eighths),
            section(1, High, 0.9, D::Backbeat, H::None, true, true, false).as_part(Part::Outro),
        ],
    )
}

fn rnb_halftime_70() -> FixtureSpec {
    FixtureSpec {
        acceptable_alt_bpm: Some(140.0),
        ..base(
            "rnb_halftime_70",
            "R&B: a beatless sung intro, a half-time feel with sixteenth hats (a tracker may read 140), and a quiet chord outro.",
            103,
            70.0,
            key(4, Mode::Minor),
            vec![
                section(4, Intro, 0.3, D::None, H::None, false, true, false)
                    .sung(Vocal::Hook)
                    .as_part(Part::Intro),
                verse(8, 0.5, D::HalfTime, H::Sixteenths),
                hook(8, 0.75, D::HalfTime, H::Sixteenths),
                verse(8, 0.5, D::HalfTime, H::Sixteenths),
                hook(8, 0.75, D::HalfTime, H::Sixteenths),
                section(4, Outro, 0.25, D::None, H::None, false, true, false).as_part(Part::Outro),
            ],
        )
    }
}

fn edm_drop_128() -> FixtureSpec {
    let breakdown = || {
        section(8, Low, 0.3, D::None, H::None, false, true, true)
            .sung(Vocal::Hook)
            .as_part(Part::Breakdown)
    };
    let drop =
        || section(16, High, 1.0, D::FourOnFloor, H::Offbeat, true, true, true).as_part(Part::Drop);
    base(
        "edm_drop_128",
        "EDM: 16-bar kick intro, breakdown with a sung hook, build, drop, again, 16-bar kick outro.",
        104,
        128.0,
        key(5, Mode::Minor),
        vec![
            section(
                16,
                Intro,
                0.35,
                D::KickOnly,
                H::Offbeat,
                false,
                false,
                false,
            )
            .as_part(Part::Intro),
            breakdown(),
            section(
                8,
                Low,
                0.6,
                D::FourOnFloor,
                H::Sixteenths,
                false,
                true,
                true,
            )
            .sung(Vocal::Hook)
            .as_part(Part::Build),
            drop(),
            breakdown(),
            drop(),
            section(
                16,
                Outro,
                0.35,
                D::KickOnly,
                H::Offbeat,
                false,
                false,
                false,
            )
            .as_part(Part::Outro),
        ],
    )
}

fn pop_hook_first_118() -> FixtureSpec {
    base(
        "pop_hook_first_118",
        "Pop that opens straight on the hook, full band and vocal, and ends cold: there is no quiet intro to mix into.",
        105,
        118.0,
        key(2, Mode::Major),
        vec![
            hook(8, 0.85, D::Backbeat, H::Eighths),
            verse(8, 0.55, D::Backbeat, H::Eighths),
            hook(8, 0.85, D::Backbeat, H::Eighths),
            verse(8, 0.55, D::Backbeat, H::Eighths),
            hook(8, 0.9, D::Backbeat, H::Eighths),
        ],
    )
}

fn trap_140() -> FixtureSpec {
    FixtureSpec {
        acceptable_alt_bpm: Some(70.0),
        ..base(
            "trap_140",
            "Trap: half-time drums at 140 (reads as 70), sixteenth hats, long 808 bass notes, a hats-and-chords intro.",
            106,
            140.0,
            key(7, Mode::Minor),
            vec![
                section(4, Intro, 0.35, D::None, H::Sixteenths, false, true, false)
                    .as_part(Part::Intro),
                verse(16, 0.6, D::HalfTime, H::Sixteenths),
                hook(8, 0.9, D::HalfTime, H::Sixteenths),
                verse(16, 0.6, D::HalfTime, H::Sixteenths),
                hook(8, 0.9, D::HalfTime, H::Sixteenths),
                section(4, Outro, 0.3, D::None, H::None, false, true, false).as_part(Part::Outro),
            ],
        )
    }
}

fn rock_live_drift_120() -> FixtureSpec {
    FixtureSpec {
        tempo: TempoMap {
            start_bpm: 118.0,
            changes: vec![TempoChange {
                at_bar: 1,
                to_bpm: 122.0,
                over_bars: 40,
            }],
            wobble: Some(Wobble {
                depth: 0.006,
                period_bars: 4.0,
            }),
        },
        ..base(
            "rock_live_drift_120",
            "Live band: no DJ intro, tempo drifting 118 to 122 with a human wobble, loud to the last bar.",
            107,
            118.0,
            key(9, Mode::Major),
            vec![
                verse(8, 0.65, D::Backbeat, H::Eighths),
                hook(8, 0.9, D::Backbeat, H::Eighths),
                verse(8, 0.65, D::Backbeat, H::Eighths),
                hook(8, 0.9, D::Backbeat, H::Eighths),
                section(8, High, 0.8, D::Backbeat, H::Eighths, true, true, true)
                    .as_part(Part::Bridge),
                hook(8, 1.0, D::Backbeat, H::Eighths),
            ],
        )
    }
}

fn ballad_beatless_76() -> FixtureSpec {
    FixtureSpec {
        fade_out_s: 10.0,
        ..base(
            "ballad_beatless_76",
            "Ballad: no drums for the first minute (chords, then bass, under the vocal), then a backbeat, and a fade-out.",
            108,
            76.0,
            key(10, Mode::Major),
            vec![
                section(4, Intro, 0.2, D::None, H::None, false, true, false).as_part(Part::Intro),
                section(8, Low, 0.35, D::None, H::None, false, true, false)
                    .sung(Vocal::Verse)
                    .as_part(Part::Verse),
                section(8, Low, 0.5, D::None, H::None, true, true, false)
                    .sung(Vocal::Hook)
                    .as_part(Part::Hook),
                verse(8, 0.55, D::Backbeat, H::Eighths),
                hook(8, 0.8, D::Backbeat, H::Eighths),
                section(4, Outro, 0.3, D::None, H::None, false, true, false).as_part(Part::Outro),
            ],
        )
    }
}

/// Looks up a fixture by name.
pub fn find(name: &str) -> Option<FixtureSpec> {
    catalog().into_iter().find(|f| f.name == name)
}

fn key(tonic: i32, mode: Mode) -> Option<Key> {
    Some(Key::new(PitchClass::wrapping(tonic), mode))
}

fn constant(bpm: f64) -> TempoMap {
    TempoMap {
        start_bpm: bpm,
        changes: vec![],
        wobble: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn base(
    name: &str,
    purpose: &str,
    seed: u64,
    bpm: f64,
    key: Option<Key>,
    sections: Vec<SectionSpec>,
) -> FixtureSpec {
    FixtureSpec {
        name: name.to_owned(),
        purpose: purpose.to_owned(),
        seed,
        sample_rate_hz: 44_100,
        beats_per_bar: 4,
        pickup_beats: 0,
        lead_silence_s: 0.0,
        tail_silence_s: 0.5,
        key,
        tempo: constant(bpm),
        kick: KickSound::DEFAULT,
        swing: Swing::STRAIGHT,
        level_db: -3.0,
        sections,
        acceptable_alt_bpm: None,
        expect_low_meter_confidence: false,
        fade_out_s: 0.0,
        stops: Vec::new(),
    }
}

/// A DJ-friendly club track: kick-only intro and outro around a full arrangement.
fn house_arrangement(intro_bars: u32, outro_bars: u32) -> Vec<SectionSpec> {
    vec![
        section(
            intro_bars,
            Intro,
            0.3,
            D::KickOnly,
            H::None,
            false,
            false,
            false,
        ),
        section(16, Low, 0.5, D::FourOnFloor, H::Offbeat, true, false, false),
        section(
            16,
            High,
            0.9,
            D::FourOnFloor,
            H::Sixteenths,
            true,
            true,
            true,
        ),
        section(8, Low, 0.3, D::None, H::None, false, true, false),
        section(
            16,
            High,
            0.95,
            D::FourOnFloor,
            H::Sixteenths,
            true,
            true,
            true,
        ),
        section(
            outro_bars,
            Outro,
            0.3,
            D::KickOnly,
            H::None,
            false,
            false,
            false,
        ),
    ]
}

fn house_124_am() -> FixtureSpec {
    base(
        "house_124_am",
        "Reference club track: 16-bar kick-only intro and outro, breakdown, A minor. Downbeat \
         phase must be carried from the body into the kick-only intro and outro.",
        1,
        124.0,
        key(9, Mode::Minor),
        house_arrangement(16, 16),
    )
}

fn kick_only_128() -> FixtureSpec {
    FixtureSpec {
        expect_low_meter_confidence: true,
        ..base(
            "kick_only_128",
            "A kick on every beat and nothing else: downbeat phase is undeterminable, so meter \
             confidence must be low.",
            2,
            128.0,
            None,
            vec![section(
                32,
                Intro,
                0.3,
                D::KickOnly,
                H::None,
                false,
                false,
                false,
            )],
        )
    }
}

fn kick_attack(name: &str, kick: KickSound) -> FixtureSpec {
    FixtureSpec {
        kick,
        ..base(
            name,
            "Identical to its sharp/soft twin except for the kick attack. Refined beats must land \
             on the same point of the attack in both.",
            3,
            126.0,
            key(2, Mode::Minor),
            vec![
                section(8, Intro, 0.3, D::KickOnly, H::None, false, false, false),
                section(16, High, 0.8, D::FourOnFloor, H::Offbeat, true, true, false),
                section(8, Outro, 0.3, D::KickOnly, H::None, false, false, false),
            ],
        )
    }
}

fn drift_linear() -> FixtureSpec {
    FixtureSpec {
        tempo: TempoMap {
            start_bpm: 122.0,
            changes: vec![TempoChange {
                at_bar: 1,
                to_bpm: 126.0,
                over_bars: 48,
            }],
            wobble: None,
        },
        ..base(
            "drift_linear_122_126",
            "Live-band drift: tempo rises linearly from 122 to 126 BPM over 48 bars.",
            4,
            122.0,
            key(2, Mode::Major),
            vec![
                section(16, Low, 0.5, D::Backbeat, H::Eighths, true, true, false),
                section(16, High, 0.8, D::Backbeat, H::Sixteenths, true, true, true),
                section(16, Low, 0.5, D::Backbeat, H::Eighths, true, true, false),
            ],
        )
    }
}

fn wobble_100() -> FixtureSpec {
    FixtureSpec {
        tempo: TempoMap {
            start_bpm: 100.0,
            changes: vec![],
            wobble: Some(Wobble {
                depth: 0.008,
                period_bars: 8.0,
            }),
        },
        ..base(
            "wobble_100",
            "Human timing: tempo wobbles ±0.8% around 100 BPM with an 8-bar period.",
            5,
            100.0,
            key(4, Mode::Minor),
            vec![
                section(16, Low, 0.5, D::Backbeat, H::Eighths, true, true, false),
                section(16, High, 0.8, D::Backbeat, H::Eighths, true, true, true),
            ],
        )
    }
}

fn tempo_change() -> FixtureSpec {
    FixtureSpec {
        tempo: TempoMap {
            start_bpm: 120.0,
            changes: vec![TempoChange {
                at_bar: 17,
                to_bpm: 128.0,
                over_bars: 0,
            }],
            wobble: None,
        },
        ..base(
            "tempo_change_120_128",
            "Mid-track tempo step from 120 to 128 BPM at the bar-17 section boundary.",
            6,
            120.0,
            key(7, Mode::Major),
            vec![
                section(16, Low, 0.5, D::FourOnFloor, H::Offbeat, true, true, false),
                section(
                    16,
                    High,
                    0.8,
                    D::FourOnFloor,
                    H::Sixteenths,
                    true,
                    true,
                    true,
                ),
            ],
        )
    }
}

fn halftime_140() -> FixtureSpec {
    base(
        "halftime_140",
        "A half-time section (snare on 3) between backbeat sections; tempo stays 140 BPM.",
        7,
        140.0,
        key(5, Mode::Minor),
        vec![
            section(16, Low, 0.6, D::Backbeat, H::Eighths, true, true, false),
            section(16, High, 0.8, D::HalfTime, H::Sixteenths, true, true, true),
            section(8, Low, 0.6, D::Backbeat, H::Eighths, true, true, false),
        ],
    )
}

fn hiphop_85() -> FixtureSpec {
    FixtureSpec {
        acceptable_alt_bpm: Some(170.0),
        ..base(
            "hiphop_85",
            "Syncopated boom-bap kick at 85 BPM (pairs with dnb_170 for half/double tempo).",
            8,
            85.0,
            key(0, Mode::Minor),
            vec![
                section(4, Intro, 0.3, D::None, H::None, false, true, false),
                section(20, Low, 0.6, D::HipHop, H::Eighths, true, true, false),
            ],
        )
    }
}

fn dnb_170() -> FixtureSpec {
    FixtureSpec {
        acceptable_alt_bpm: Some(85.0),
        ..base(
            "dnb_170",
            "Drum and bass break at 170 BPM (pairs with hiphop_85 for half/double tempo).",
            9,
            170.0,
            key(10, Mode::Minor),
            vec![
                section(
                    16,
                    Intro,
                    0.4,
                    D::Breakbeat,
                    H::Sixteenths,
                    false,
                    false,
                    false,
                ),
                section(32, High, 0.9, D::Breakbeat, H::Sixteenths, true, true, true),
            ],
        )
    }
}

fn swing_96() -> FixtureSpec {
    FixtureSpec {
        swing: Swing {
            ratio: 0.62,
            unit_beats: 0.25,
        },
        ..base(
            "swing_96",
            "Swung sixteenths (62%) on hats and syncopated kicks at 96 BPM.",
            10,
            96.0,
            key(3, Mode::Major),
            vec![
                section(8, Intro, 0.4, D::HipHop, H::Sixteenths, false, true, false),
                section(16, Low, 0.6, D::HipHop, H::Sixteenths, true, true, false),
            ],
        )
    }
}

fn dembow_96() -> FixtureSpec {
    base(
        "dembow_96",
        "Reggaeton dembow (snare on the 3-3-2 sixteenth pattern) at 96 BPM.",
        11,
        96.0,
        key(2, Mode::Minor),
        vec![
            section(8, Intro, 0.4, D::Dembow, H::None, false, false, false),
            section(24, High, 0.8, D::Dembow, H::Eighths, true, true, true),
        ],
    )
}

fn beatless_intro_124() -> FixtureSpec {
    base(
        "beatless_intro_124",
        "A 16-bar beatless pad intro: the grid must extend through it with zero-weight beats.",
        12,
        124.0,
        key(7, Mode::Minor),
        vec![
            section(16, Intro, 0.2, D::None, H::None, false, true, false),
            section(16, Low, 0.6, D::FourOnFloor, H::Offbeat, true, true, false),
            section(
                16,
                High,
                0.9,
                D::FourOnFloor,
                H::Sixteenths,
                true,
                true,
                true,
            ),
        ],
    )
}

fn waltz_120() -> FixtureSpec {
    FixtureSpec {
        beats_per_bar: 3,
        expect_low_meter_confidence: true,
        ..base(
            "waltz_3_4_120",
            "3/4 meter: a 4/4 assumption cannot fit, so meter confidence must be low.",
            13,
            120.0,
            key(5, Mode::Major),
            vec![
                section(16, Low, 0.5, D::Backbeat, H::None, true, true, false),
                section(16, High, 0.8, D::Backbeat, H::Eighths, true, true, true),
            ],
        )
    }
}

fn irregular_structure_124() -> FixtureSpec {
    FixtureSpec {
        pickup_beats: 1,
        ..base(
            "irregular_structure_124",
            "A one-beat pickup before bar 1, a 4-bar section and a 2-bar tag: boundaries are \
             on downbeats but not on 8-bar multiples.",
            14,
            124.0,
            key(8, Mode::Major),
            vec![
                section(8, Intro, 0.3, D::KickOnly, H::None, false, false, false),
                section(4, Low, 0.4, D::None, H::None, true, true, false),
                section(
                    16,
                    High,
                    0.9,
                    D::FourOnFloor,
                    H::Sixteenths,
                    true,
                    true,
                    true,
                ),
                section(2, Low, 0.5, D::None, H::None, false, true, true),
                section(
                    16,
                    High,
                    0.9,
                    D::FourOnFloor,
                    H::Sixteenths,
                    true,
                    true,
                    true,
                ),
                section(8, Outro, 0.3, D::KickOnly, H::None, false, false, false),
            ],
        )
    }
}

fn silence_padded_124() -> FixtureSpec {
    FixtureSpec {
        lead_silence_s: 2.0,
        tail_silence_s: 3.0,
        ..base(
            "silence_padded_124",
            "2 s of leading and 3 s of trailing digital silence around the music.",
            15,
            124.0,
            key(0, Mode::Major),
            vec![section(
                16,
                High,
                0.8,
                D::FourOnFloor,
                H::Offbeat,
                true,
                true,
                false,
            )],
        )
    }
}

fn atonal_percussion_118() -> FixtureSpec {
    base(
        "atonal_percussion_118",
        "Drums and inharmonic toms only: no key exists, so key confidence must be low.",
        16,
        118.0,
        None,
        vec![
            section(
                8,
                Intro,
                0.4,
                D::Percussion,
                H::Eighths,
                false,
                false,
                false,
            ),
            section(
                16,
                High,
                0.8,
                D::FourOnFloor,
                H::Sixteenths,
                false,
                false,
                false,
            ),
        ],
    )
}

fn quiet_122() -> FixtureSpec {
    FixtureSpec {
        level_db: -20.0,
        ..base(
            "quiet_122",
            "A quietly mastered track (peak -21 dBFS) for loudness normalization.",
            17,
            122.0,
            key(11, Mode::Minor),
            vec![
                section(8, Intro, 0.3, D::KickOnly, H::None, false, false, false),
                section(16, High, 0.8, D::FourOnFloor, H::Offbeat, true, true, false),
            ],
        )
    }
}

fn house_48k_124() -> FixtureSpec {
    FixtureSpec {
        sample_rate_hz: 48_000,
        level_db: -1.0,
        ..base(
            "house_48k_124",
            "A 48 kHz file (most fixtures are 44.1 kHz) to exercise resampling.",
            18,
            124.0,
            key(1, Mode::Major),
            house_arrangement(8, 8),
        )
    }
}

/// One short track per key (all 24), named by its number-and-letter key code (`08b` is C major).
fn key_suite() -> Vec<FixtureSpec> {
    let mut out = Vec::with_capacity(24);
    for tonic in 0..12 {
        for mode in [Mode::Major, Mode::Minor] {
            let k = Key::new(PitchClass::wrapping(tonic), mode);
            let number = k.circle_position().letter_code_number();
            let name = format!(
                "key_{:02}{}_{}",
                number,
                if mode == Mode::Major { 'b' } else { 'a' },
                k.to_string().to_lowercase().replace('#', "s")
            );
            out.push(base(
                &name,
                "Key detection: one key, cadential progression, drums, bass, pads and lead.",
                100 + u64::from(number) * 2 + u64::from(mode == Mode::Minor),
                120.0,
                Some(k),
                vec![
                    section(4, Intro, 0.4, D::Backbeat, H::Eighths, true, true, false),
                    section(8, High, 0.8, D::Backbeat, H::Eighths, true, true, true),
                ],
            ));
        }
    }
    out
}

/// Fixtures used for the committed MP3 files (short, to keep the repository small).
pub fn mp3_sources() -> Vec<FixtureSpec> {
    vec![FixtureSpec {
        lead_silence_s: 0.0,
        tail_silence_s: 0.0,
        ..base(
            "mp3_source_124",
            "Source for the committed MP3 fixtures (gapless and non-gapless encodes).",
            19,
            124.0,
            key(9, Mode::Minor),
            vec![
                section(4, Intro, 0.3, D::KickOnly, H::None, false, false, false),
                section(8, High, 0.8, D::FourOnFloor, H::Offbeat, true, true, false),
            ],
        )
    }]
}

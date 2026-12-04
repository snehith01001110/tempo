//! EN-02 (ADR 0025): clips that name their stems; the same track on two decks.
//!
//! A fixture's exact stems: its vocal on one deck with an echo, its instrumental dry on
//! another; what each deck plays, what plays where the stems are not loaded, and what a split
//! song stretched on two decks sounds like against the same song stretched whole (the residual
//! that decides whether a split song may be stretched).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use dj_core::config::EngineConfig;
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::stems::Stem;
use dj_core::timeline::{
    AutomationLane, Clip, CurveShape, DeckLanes, LanePoint, MasterLanes, MediaRef,
    TIMELINE_SCHEMA_VERSION, Timeline, TimelineLimits, WarpAnchor, WarpMap,
};
use dj_engine::{MediaLibrary, StemBuffers, TrackBuffer, render};

/// Source second the passage starts at.
const FROM_S: f64 = 10.0;
/// Output seconds rendered.
const LEN_S: f64 = 20.0;
/// Output second the vocal's echo opens.
const ECHO_S: f64 = 12.0;
/// Trim on every clip, so the master limiter never acts and decks add up.
const TRIM_DB: f32 = -12.0;

struct Song {
    cfg: EngineConfig,
    sr: u32,
    /// Engine-rate buffers: the mix (the four summed), and each stem in `Stem::ALL` order.
    mix: TrackBuffer,
    stems: [TrackBuffer; 4],
    /// The stems as the engine holds them.
    buffers: StemBuffers,
}

fn song() -> Song {
    let cfg = EngineConfig::default();
    let sr = cfg.sample_rate_hz;
    let spec = dj_fixtures::find("pop_hook_first_118").unwrap();
    let rendered = dj_fixtures::render(&spec);
    let stems: [TrackBuffer; 4] = Stem::ALL.map(|s| {
        let decoded = DecodedAudio {
            sample_rate_hz: rendered.stems.sample_rate_hz,
            channels: rendered.stems.get(s).unwrap().to_vec(),
            gapless_trimmed: true,
            codec: "stems".into(),
        };
        TrackBuffer::from_decoded(&decoded, sr).unwrap()
    });
    let sum = |side: fn(&TrackBuffer) -> &Vec<f32>| -> Vec<f32> {
        (0..stems[0].frames())
            .map(|i| stems.iter().map(|s| side(s)[i]).sum())
            .collect()
    };
    let mix = TrackBuffer {
        left: sum(|b| &b.left),
        right: sum(|b| &b.right),
    };
    let buffers = StemBuffers::from_audio(&rendered.stems, sr).unwrap();
    Song {
        cfg,
        sr,
        mix,
        stems,
        buffers,
    }
}

fn id(name: &str) -> TrackId {
    TrackId(Digest::of_bytes(name.as_bytes()))
}

fn lane(points: &[(u64, f32)]) -> Option<AutomationLane> {
    Some(AutomationLane {
        points: points
            .iter()
            .map(|&(at, value)| LanePoint {
                at,
                value,
                shape: CurveShape::Hold,
            })
            .collect(),
    })
}

/// A clip of `track` on `deck` playing `LEN_S` from `FROM_S` at `ratio` source seconds per
/// output second.
fn clip(sr: u32, deck: u8, track: &str, ratio: f64, sources: Option<Vec<Stem>>) -> Clip {
    let s = f64::from(sr);
    Clip {
        deck,
        media: MediaRef {
            track_id: id(track),
            path: None,
        },
        trim_db: TRIM_DB,
        warp: WarpMap {
            anchors: vec![
                WarpAnchor {
                    output_sample: 0,
                    source_frame: FROM_S * s,
                    jump_to: None,
                },
                WarpAnchor {
                    output_sample: (LEN_S * s) as u64,
                    source_frame: (FROM_S + LEN_S * ratio) * s,
                    jump_to: None,
                },
            ],
        },
        lanes: DeckLanes::default(),
        sources,
    }
}

fn timeline(sr: u32, clips: Vec<Clip>) -> Timeline {
    Timeline {
        schema_version: TIMELINE_SCHEMA_VERSION,
        sample_rate_hz: sr,
        revision: 1,
        start_sample: 0,
        clips,
        master: MasterLanes::default(),
    }
}

const VOCALS: [Stem; 1] = [Stem::Vocals];
const REST: [Stem; 3] = [Stem::Drums, Stem::Bass, Stem::Other];

/// The vocal with an echo from `ECHO_S` on.
fn echoed(mut c: Clip, sr: u32) -> Clip {
    let at = (ECHO_S * f64::from(sr)) as u64;
    c.lanes.echo_send = lane(&[(0, 0.0), (at, 0.8)]);
    c.lanes.echo_feedback = lane(&[(0, 0.6)]);
    c.lanes.echo_delay_samples = lane(&[(0, (0.375 * f64::from(sr)) as f32)]);
    c
}

impl Song {
    /// Media: the song (with its stems unless `stems` is false), and its instrumental and
    /// vocal as tracks of their own (the references).
    fn media(&self, stems: bool) -> MediaLibrary {
        let mut m = MediaLibrary::new();
        m.insert(id("song"), self.mix.clone());
        if stems {
            m.insert_stems(id("song"), self.buffers.clone());
        }
        let k = |s: Stem| Stem::ALL.iter().position(|x| *x == s).unwrap();
        let add = |parts: &[Stem], side: fn(&TrackBuffer) -> &Vec<f32>| -> Vec<f32> {
            (0..self.mix.frames())
                .map(|i| {
                    // In the store's order (vocals, drums, bass) then other, as the deck sums.
                    let mut v = 0.0f32;
                    for s in Stem::ALL {
                        if parts.contains(&s) {
                            v += side(&self.stems[k(s)])[i];
                        }
                    }
                    v
                })
                .collect()
        };
        m.insert(
            id("instrumental"),
            TrackBuffer {
                left: add(&REST, |b| &b.left),
                right: add(&REST, |b| &b.right),
            },
        );
        m.insert(
            id("vocal"),
            TrackBuffer {
                left: add(&VOCALS, |b| &b.left),
                right: add(&VOCALS, |b| &b.right),
            },
        );
        m
    }

    fn render(&self, media: &MediaLibrary, clips: Vec<Clip>) -> Vec<f32> {
        let t = timeline(self.sr, clips);
        t.validate(&TimelineLimits::default()).unwrap();
        let frames = (LEN_S * f64::from(self.sr)) as usize;
        let out = render(&self.cfg, media, t, Vec::new(), frames).unwrap();
        out.left[..frames].to_vec()
    }
}

/// Energy of `a - b` against the energy of `b` over output seconds `[from, to)`, dB.
fn residual_db(a: &[f32], b: &[f32], sr: u32, from: f64, to: f64) -> f64 {
    let (i, j) = (
        (from * f64::from(sr)) as usize,
        (to * f64::from(sr)) as usize,
    );
    let (mut err, mut sig) = (0.0f64, 0.0f64);
    for (x, y) in a[i..j].iter().zip(&b[i..j]) {
        err += f64::from(x - y).powi(2);
        sig += f64::from(*y).powi(2);
    }
    10.0 * (err.max(1e-30) / sig.max(1e-30)).log10()
}

fn sum(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(x, y)| x + y).collect()
}

#[test]
fn an_acapella_echoes_out_over_its_instrumental_played_dry() {
    let song = song();
    let sr = song.sr;
    let media = song.media(true);
    let acapella = echoed(clip(sr, 2, "song", 1.0, Some(VOCALS.to_vec())), sr);
    let instrumental = clip(sr, 3, "song", 1.0, Some(REST.to_vec()));
    let both = song.render(&media, vec![acapella.clone(), instrumental.clone()]);
    let alone_a = song.render(&media, vec![acapella.clone()]);
    let alone_b = song.render(&media, vec![instrumental]);
    // References: the instrumental and the vocal as tracks of their own, played whole.
    let dry_rest = song.render(&media, vec![clip(sr, 3, "instrumental", 1.0, None)]);
    let echoed_vocal = song.render(&media, vec![echoed(clip(sr, 2, "vocal", 1.0, None), sr)]);
    let whole = song.render(&media, vec![clip(sr, 0, "song", 1.0, None)]);

    let instrumental_dry = residual_db(&alone_b, &dry_rest, sr, 0.5, LEN_S);
    let vocal_echoed = residual_db(&alone_a, &echoed_vocal, sr, 0.5, LEN_S);
    let adds_up = residual_db(&both, &sum(&alone_a, &alone_b), sr, 0.5, LEN_S);
    let before_echo = residual_db(&both, &whole, sr, 0.5, ECHO_S);
    let echo_heard = residual_db(&both, &whole, sr, ECHO_S + 0.5, LEN_S);
    println!(
        "instrumental deck vs the instrumental whole: {instrumental_dry:.1} dB; vocal deck vs \
         the vocal echoed whole: {vocal_echoed:.1} dB; two decks vs each alone summed: \
         {adds_up:.1} dB; vs the song whole before the echo {before_echo:.1} dB, after \
         {echo_heard:.1} dB"
    );
    assert!(instrumental_dry < -90.0, "the instrumental plays dry");
    assert!(vocal_echoed < -90.0, "the echo is the vocal's alone");
    assert!(adds_up < -90.0, "the decks add up");
    assert!(
        before_echo < -90.0,
        "before the echo the two decks are the song"
    );
    assert!(echo_heard > -30.0, "the echo is heard");
}

#[test]
fn without_its_stems_a_split_song_plays_once() {
    let song = song();
    let sr = song.sr;
    let media = song.media(false);
    let acapella = echoed(clip(sr, 2, "song", 1.0, Some(VOCALS.to_vec())), sr);
    let instrumental = clip(sr, 3, "song", 1.0, Some(REST.to_vec()));
    let alone_a = song.render(&media, vec![acapella.clone()]);
    let both = song.render(&media, vec![acapella, instrumental.clone()]);
    let whole = song.render(&media, vec![clip(sr, 3, "song", 1.0, None)]);
    let peak = alone_a.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let r = residual_db(&both, &whole, sr, 0.5, LEN_S);
    println!(
        "without stems: the acapella's peak {peak}; the two decks vs the song whole {r:.1} dB"
    );
    assert_eq!(
        peak, 0.0,
        "a clip without the drums is silent without stems"
    );
    assert!(r < -90.0, "the clip with the drums plays the mix");
}

/// The measurement ADR 0025 rests on: a song split over two decks, each stretching its part,
/// against the same song stretched whole on one deck.
#[test]
fn a_split_song_stretched_on_two_decks_against_the_song_stretched_whole() {
    let song = song();
    let sr = song.sr;
    let media = song.media(true);
    let mut stretched = f64::NEG_INFINITY;
    for ratio in [1.0, 1.02, 1.04] {
        let whole = song.render(&media, vec![clip(sr, 0, "song", ratio, None)]);
        let split_clips = vec![
            clip(sr, 0, "song", ratio, Some(VOCALS.to_vec())),
            clip(sr, 1, "song", ratio, Some(REST.to_vec())),
        ];
        let t = timeline(sr, split_clips.clone());
        let valid = t.validate(&TimelineLimits::default());
        // The engine refuses what the rule forbids: each part rendered alone on its deck and
        // the two summed (the decks add up exactly, as the test above shows).
        let split = sum(
            &song.render(&media, vec![split_clips[0].clone()]),
            &song.render(&media, vec![split_clips[1].clone()]),
        );
        // The whole song on the other deck: how far one deck's stretcher is from another's
        // on the same input (their steps are staggered, EN-04).
        let other_deck = song.render(&media, vec![clip(sr, 1, "song", ratio, None)]);
        let r = residual_db(&split, &whole, sr, 2.0, LEN_S - 1.0);
        let worst = (2..(LEN_S as usize - 1))
            .map(|s| residual_db(&split, &whole, sr, s as f64, s as f64 + 1.0))
            .fold(f64::NEG_INFINITY, f64::max);
        let decks = residual_db(&other_deck, &whole, sr, 2.0, LEN_S - 1.0);
        println!(
            "ratio {ratio}: split against whole {r:.1} dB (worst second {worst:.1} dB); the \
             whole song on another deck against it {decks:.1} dB; validator: {valid:?}"
        );
        if ratio == 1.0 {
            assert!(
                r < -90.0,
                "at its own tempo a split song is the song: {r:.1} dB"
            );
            assert!(valid.is_ok());
        } else {
            stretched = stretched.max(r);
            assert!(matches!(
                valid,
                Err(dj_core::timeline::TimelineError::SplitStretched { .. })
            ));
        }
    }
    // The rule (ADR 0025): over -30 dB, a split song plays at its own tempo.
    assert!(
        stretched > -30.0,
        "{stretched:.1} dB: the rule would not be needed"
    );
}

/// A tease: eight seconds of the song's later bars without its vocal under another track,
/// then, later, the song's real entry on another deck. Each plays what it names.
#[test]
fn a_tease_of_a_song_then_the_song() {
    let song = song();
    let sr = song.sr;
    let s = f64::from(sr);
    let media = song.media(true);
    let at = |out_s: f64, src_s: f64| WarpAnchor {
        output_sample: (out_s * s) as u64,
        source_frame: src_s * s,
        jump_to: None,
    };
    let span = |c: &mut Clip, out_s: f64, src_s: f64, len_s: f64| {
        c.warp.anchors = vec![at(out_s, src_s), at(out_s + len_s, src_s + len_s)];
    };
    // Another track (the vocal, as a stand-in) plays throughout on deck 0.
    let mut other = clip(sr, 0, "vocal", 1.0, None);
    span(&mut other, 0.0, 30.0, LEN_S);
    let mut tease = clip(sr, 2, "song", 1.0, Some(REST.to_vec()));
    span(&mut tease, 2.0, 60.0, 8.0);
    let mut entry = clip(sr, 1, "song", 1.0, None);
    span(&mut entry, 14.0, 10.0, LEN_S - 14.0);
    let all = song.render(&media, vec![other.clone(), tease.clone(), entry.clone()]);
    let alone_other = song.render(&media, vec![other]);
    let tease_part: Vec<f32> = all.iter().zip(&alone_other).map(|(x, y)| x - y).collect();
    // The references: the instrumental at the tease's bars; the song whole from its entry.
    let mut rest = clip(sr, 2, "instrumental", 1.0, None);
    span(&mut rest, 2.0, 60.0, 8.0);
    let rest = song.render(&media, vec![rest]);
    let mut whole = clip(sr, 1, "song", 1.0, None);
    span(&mut whole, 14.0, 10.0, LEN_S - 14.0);
    let whole = song.render(&media, vec![whole]);
    let teased = residual_db(&tease_part, &rest, sr, 2.0, 10.0);
    let entered = residual_db(&tease_part, &whole, sr, 14.0, LEN_S);
    let between = tease_part[(10.5 * s) as usize..(13.5 * s) as usize]
        .iter()
        .fold(0.0f32, |m, v| m.max(v.abs()));
    println!(
        "tease vs the instrumental {teased:.1} dB; entry vs the song {entered:.1} dB; between {between}"
    );
    assert!(teased < -90.0 && entered < -90.0);
    assert!(
        between < 1e-6,
        "nothing of the song between the tease and its entry"
    );
}

//! TX-07: the mashup map and the mashup passage, on the fixtures' exact stems. Two fixtures
//! built to fit (the same key, one singing, one an instrumental of the same style and tempo):
//! the map ranks the fitting pair first, finds the shift when the instrumental is rendered a
//! semitone away, and offers nothing for a pair a tritone apart. The passage, planned from the
//! map, plays one vocal at a time over the other song's music and passes every gate; were it
//! to fail S6 or S9, its repairs are its next-best forms (an acapella bridge, then a blend).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_audit::audition::Auditioner;
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::mashup::MashupFit;
use dj_core::stems::{Stem, StemAudio, StemLayer};
use dj_core::transition::{AcapellaDirection, TemplateKind};
use dj_engine::{EngineError, MediaLibrary, StemBuffers, TrackBuffer};
use dj_fixtures::FixtureSpec;
use dj_fixtures::Vocal;
use dj_planner::mashup::{MashupSide, fits, map};
use dj_planner::{Fault, PlanTrack, Planner, Repair, SetPlan, SetState, Step, compile};

/// Output seconds per measured block.
const BLOCK_S: f64 = 0.1;
/// A part is sounding above this, dBFS (0.1 s RMS).
const ON_DB: f64 = -45.0;

struct Song {
    id: TrackId,
    stems: StemAudio,
    audio: Arc<TrackBuffer>,
    track: PlanTrack,
    layer: StemLayer,
}

fn config() -> Config {
    let mut config = Config::default();
    config.analysis.beat_tracker = BeatTrackerChoice::Dsp;
    config.analysis.stems.system_activity = false;
    config
}

fn song(spec: &FixtureSpec, config: &Config) -> Song {
    let r = dj_fixtures::render(spec);
    let id = TrackId(Digest::of_bytes(spec.name.as_bytes()));
    let decoded = DecodedAudio {
        sample_rate_hz: r.truth.sample_rate_hz,
        channels: vec![r.left.clone(), r.right.clone()],
        gapless_trimmed: true,
        codec: "pcm".to_owned(),
    };
    let mut analyzer = Analyzer::new(config.analysis.clone(), None);
    let (analysis, _) = analyzer
        .analyze_decoded(&decoded, Default::default(), id, "fixture")
        .unwrap();
    let beats: Vec<f64> = analysis
        .grid
        .as_ref()
        .unwrap()
        .beats
        .iter()
        .map(|b| b.time_s)
        .collect();
    let layer = dj_analysis::stem_layer::stem_layer(&r.stems, "exact:1", &beats).unwrap();
    let lines: Vec<(f64, f64)> = r
        .truth
        .vocal_lines
        .iter()
        .map(|l| (l.start_s, l.end_s))
        .collect();
    Song {
        id,
        stems: r.stems.clone(),
        audio: Arc::new(TrackBuffer::from_decoded(&decoded, config.engine.sample_rate_hz).unwrap()),
        track: {
            let mut t = PlanTrack::new(
                id,
                Some(Arc::new(analysis)),
                r.left.len() as f64 / f64::from(r.truth.sample_rate_hz),
            );
            t.has_stems = true;
            t.vocal_lines = Some(lines.into());
            t
        },
        layer,
    }
}

/// The pop song, four minutes long.
fn singer() -> FixtureSpec {
    let mut s = dj_fixtures::find("pop_hook_first_118")
        .unwrap()
        .at_length(240.0);
    s.name = "mashup_singer".to_owned();
    s
}

/// An instrumental in the pop song's style and tempo, another seed, its key `tonic`
/// semitones from C (the singer's is 2, D major).
fn instrumental(name: &str, tonic: i32) -> FixtureSpec {
    let mut s = singer();
    s.name = name.to_owned();
    s.seed = 907;
    for section in &mut s.sections {
        section.vocal = Vocal::None;
    }
    if let Some(k) = s.key.as_mut() {
        k.tonic = dj_core::music::PitchClass::wrapping(tonic);
    }
    s
}

fn side(s: &Song, config: &Config) -> MashupSide {
    MashupSide::new(&s.track, &s.layer, config).unwrap()
}

fn best(f: &[MashupFit], leaves: bool) -> Option<MashupFit> {
    f.iter().copied().find(|x| x.vocal_leaves == leaves)
}

#[test]
fn the_map_ranks_the_fitting_pair_first_finds_the_shift_and_refuses_a_clash() {
    let config = config();
    let cfg = &config.planner.mashup;
    let v = song(&singer(), &config);
    let fit = song(&instrumental("mashup_fit", 2), &config);
    let up = song(&instrumental("mashup_semitone_up", 3), &config);
    let clash = song(&instrumental("mashup_tritone", 8), &config);
    let sv = side(&v, &config);
    // Every pass at the full shift range, for the record.
    for (name, s) in [("fit", &fit), ("up", &up), ("clash", &clash)] {
        let mut open = cfg.clone();
        open.min_score = -1.0;
        let all = fits(&sv, &side(s, &config), &open);
        for f in &all {
            println!(
                "{name}: leaves {} shift {} score {:.3} bars {} ({} → {})",
                f.vocal_leaves, f.shift, f.score, f.bars, f.vocal_bar, f.music_bar
            );
        }
    }
    let f_fit = fits(&sv, &side(&fit, &config), cfg);
    let f_up = fits(&sv, &side(&up, &config), cfg);
    let f_clash = fits(&sv, &side(&clash, &config), cfg);
    // The fitting pair is offered both ways round, unshifted.
    let (out, inn) = (best(&f_fit, true).unwrap(), best(&f_fit, false).unwrap());
    assert_eq!((out.shift, inn.shift), (0, 0));
    // A semitone up, the instrumental is shifted down a semitone; arriving over it (no
    // shift allowed: the outgoing song keeps its pitch) is not offered.
    let up_out = best(&f_up, true).unwrap();
    assert_eq!(up_out.shift, -1);
    assert!(best(&f_up, false).is_none(), "{f_up:?}");
    // A tritone apart, nothing within two semitones fits.
    assert!(f_clash.is_empty(), "{f_clash:?}");
    // Ranked: the fitting pair first.
    assert!(
        out.score > up_out.score,
        "{} vs {}",
        out.score,
        up_out.score
    );
    let all = map(
        &[
            sv.clone(),
            side(&fit, &config),
            side(&up, &config),
            side(&clash, &config),
        ],
        cfg,
    );
    let mut mine: Vec<&MashupFit> = all.iter().filter(|f| f.vocal == v.id).collect();
    mine.sort_by(|x, y| y.score.total_cmp(&x.score));
    assert_eq!(mine[0].music, fit.id);
    // The instrumentals give no vocal.
    assert!(all.iter().all(|f| f.vocal == v.id), "{all:?}");
}

/// `stems` with every stem but `keep` silent (`None`: all silent).
fn only(stems: &StemAudio, keep: Option<Stem>) -> StemAudio {
    StemAudio {
        sample_rate_hz: stems.sample_rate_hz,
        stems: stems
            .stems
            .iter()
            .map(|(s, ch)| {
                let ch = if Some(*s) == keep {
                    ch.clone()
                } else {
                    ch.iter().map(|c| vec![0.0; c.len()]).collect()
                };
                (*s, ch)
            })
            .collect(),
    }
}

/// The sum of `stems`' channels as a mix at the engine's rate.
fn mix_of(stems: &StemAudio, sr: u32) -> TrackBuffer {
    let frames = stems.stems[0].1[0].len();
    let side = |c: usize| -> Vec<f32> {
        (0..frames)
            .map(|i| stems.stems.iter().map(|(_, ch)| ch[c][i]).sum())
            .collect()
    };
    let decoded = DecodedAudio {
        sample_rate_hz: stems.sample_rate_hz,
        channels: vec![side(0), side(1)],
        gapless_trimmed: true,
        codec: "stems".to_owned(),
    };
    TrackBuffer::from_decoded(&decoded, sr).unwrap()
}

/// Per 0.1 s block of `from..to`, the dBFS of song `k`'s `stem` alone through `timeline`.
fn part_db(
    config: &Config,
    songs: &[&Song],
    timeline: &dj_core::timeline::Timeline,
    (k, stem): (usize, Stem),
    (from, to): (f64, f64),
) -> Vec<f64> {
    let sr = config.engine.sample_rate_hz;
    let mut media = MediaLibrary::new();
    for (j, s) in songs.iter().enumerate() {
        let stems = only(&s.stems, (j == k).then_some(stem));
        media.insert(s.id, mix_of(&stems, sr));
        media.insert_stems(s.id, StemBuffers::from_audio(&stems, sr).unwrap());
    }
    let frames = (to * f64::from(sr)) as usize;
    let out =
        dj_engine::render(&config.engine, &media, timeline.clone(), Vec::new(), frames).unwrap();
    let n = (BLOCK_S * f64::from(sr)) as usize;
    let first = (from * f64::from(sr)) as usize;
    out.left[first..frames]
        .chunks(n)
        .zip(out.right[first..frames].chunks(n))
        .map(|(l, r)| {
            let e: f64 = l
                .iter()
                .zip(r)
                .map(|(a, b)| f64::from(*a).powi(2) + f64::from(*b).powi(2))
                .sum::<f64>()
                / (2 * l.len()) as f64;
            10.0 * e.max(1e-20).log10()
        })
        .collect()
}

/// Plans `a` into `b` with the map, takes the mashup passage in `direction`, and checks it.
fn passage(a: &Song, b: &Song, direction: AcapellaDirection, config: &Config) {
    let entries = map(&[side(a, config), side(b, config)], &config.planner.mashup);
    let mut planner = Planner::new(vec![a.track.clone(), b.track.clone()], config);
    planner.add_mashups(&entries);
    assert!(
        !planner.mashup_partners(a.id).is_empty(),
        "partners: {entries:?}"
    );
    let plan = planner.begin(Some(a.id)).unwrap();
    let state = SetState {
        history: vec![plan.first],
        current_pitch: 0,
        current_free_from_s: plan.first_start_s,
        set_length: 2,
        recent: Vec::new(),
        seed: 1,
    };
    let step: Step = planner
        .options(&state, b.id)
        .unwrap()
        .into_iter()
        .filter(|s| s.transition.template == TemplateKind::MashupPassage)
        .find(|s| s.transition.params.acapella == Some(direction))
        .expect("a mashup passage");
    let t = &step.transition;
    let bars = t.params.mashup.unwrap().bars;
    println!(
        "{}: cost {:.3}, {bars} bars, pitch {}",
        t.variant(),
        step.cost,
        t.pitch_shift_semitones
    );
    if let Some(pr) = planner.predict(t) {
        println!(
            "predicted: hole {:.2} jump {:.2} bass {:.2} both {:.1} s, S6 {:?}, cut {:?}",
            pr.hole_lu,
            pr.jump_db,
            pr.bass_clash_beats,
            pr.both_audible_s,
            pr.vocal_clash_bars,
            pr.vocal_cut
        );
    }
    assert!((16..=64).contains(&bars));
    // Two voices or a key clash would repair into the next-best forms, in order.
    for fault in [Fault::VocalClash, Fault::KeyClash] {
        let repairs = planner.repairs(&state, &step, &[fault], &[]).unwrap();
        let kinds: Vec<Repair> = repairs.iter().map(|(r, _)| *r).collect();
        println!("{fault:?}: repairs {kinds:?}");
        assert!(!kinds.is_empty(), "no repair for {fault:?}");
        assert!(
            kinds
                .iter()
                .all(|r| matches!(r, Repair::AcapellaBridge | Repair::Blend)),
            "{kinds:?}"
        );
        for (r, s) in &repairs {
            match r {
                Repair::AcapellaBridge => {
                    assert_eq!(s.transition.template, TemplateKind::AcapellaBridge);
                    assert_eq!(s.transition.params.acapella, Some(direction));
                }
                _ => assert_eq!(s.transition.template, TemplateKind::BlendBassSwap),
            }
        }
    }
    // The whole set as the audition renders it, with the stems: every gate.
    let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = [a, b]
        .iter()
        .map(|s| (s.id, s.track.analysis().unwrap()))
        .collect();
    let lines: HashMap<TrackId, Vec<(f64, f64)>> = [a, b]
        .iter()
        .map(|s| (s.id, s.track.vocal_lines.as_deref().unwrap().to_vec()))
        .collect();
    let media: HashMap<TrackId, Arc<TrackBuffer>> = [a, b]
        .iter()
        .map(|s| (s.id, Arc::clone(&s.audio)))
        .collect();
    let sr = config.engine.sample_rate_hz;
    let held: HashMap<TrackId, StemBuffers> = [a, b]
        .iter()
        .map(|s| (s.id, StemBuffers::from_audio(&s.stems, sr).unwrap()))
        .collect();
    let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
        media
            .get(&id)
            .cloned()
            .ok_or_else(|| EngineError::Load(format!("{id}")))
    };
    let ids: HashSet<TrackId> = [a.id, b.id].into_iter().collect();
    let card = Auditioner::new(config, &analyses, &lines)
        .with_stems(
            Box::new(move |id, _mix, _spans| Ok(held.get(&id).cloned())),
            ids,
        )
        .render(&planner, &plan, &step, &mut load)
        .unwrap()
        .unwrap()
        .scorecard;
    println!(
        "S6 {:?} bars, hole {:.2}, jump {:.2}, failures {:?}",
        card.vocal_clash_bars, card.hole_lu, card.jump_db, card.failures
    );
    assert!(card.failures.is_empty(), "{:?}", card.failures);
    // Part by part over the overlap: never two vocals; the singer's instrumental out while
    // its vocal sings over the other's.
    let set = SetPlan {
        steps: vec![step.clone()],
        ..plan.clone()
    };
    let c = compile(&planner, &set, config).unwrap();
    let placed = &c.transitions[0];
    let span = (placed.pivot_s, placed.outgoing_end_s);
    let songs = [a, b];
    let vocals: Vec<Vec<f64>> = (0..2)
        .map(|k| part_db(config, &songs, &c.timeline, (k, Stem::Vocals), span))
        .collect();
    let both = vocals[0]
        .iter()
        .zip(&vocals[1])
        .filter(|(x, y)| **x > ON_DB && **y > ON_DB)
        .count();
    let one = vocals[0]
        .iter()
        .zip(&vocals[1])
        .filter(|(x, y)| (**x > ON_DB) != (**y > ON_DB))
        .count();
    println!(
        "{} blocks: one vocal in {one}, both in {both}",
        vocals[0].len()
    );
    assert_eq!(both, 0, "two vocals in {both} blocks");
    assert!(one * 2 >= vocals[0].len(), "one vocal in {one} blocks");
    // The singer's own drums are out in the middle of the passage, the other's in.
    let singer = usize::from(direction == AcapellaDirection::Incoming);
    let mid = (span.0 + span.1) / 2.0;
    let window = (mid - 4.0, mid + 4.0);
    let own = part_db(config, &songs, &c.timeline, (singer, Stem::Drums), window);
    let other = part_db(
        config,
        &songs,
        &c.timeline,
        (1 - singer, Stem::Drums),
        window,
    );
    assert!(own.iter().all(|x| *x < -70.0), "the singer's drums {own:?}");
    let on = other.iter().filter(|x| **x > ON_DB).count();
    assert!(
        on * 2 >= other.len(),
        "the other drums in {on} of {}",
        other.len()
    );
}

#[test]
fn an_outgoing_mashup_passage_sings_over_the_incoming_music_and_passes_every_gate() {
    let config = config();
    let v = song(&singer(), &config);
    let i = song(&instrumental("mashup_fit", 2), &config);
    passage(&v, &i, AcapellaDirection::Outgoing, &config);
}

#[test]
fn an_incoming_mashup_passage_sings_over_the_outgoing_music_and_passes_every_gate() {
    let config = config();
    let i = song(&instrumental("mashup_fit", 2), &config);
    let v = song(&singer(), &config);
    passage(&i, &v, AcapellaDirection::Incoming, &config);
}

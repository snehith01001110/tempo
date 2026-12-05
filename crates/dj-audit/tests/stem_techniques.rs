//! TX-06: the techniques that use the stems, on the fixtures' exact stems. Each family's
//! intent, measured part by part: every song's every stem rendered alone through the same
//! timeline, so what each part does in the mix is read off its own render. S6 on each through
//! the audition with the stems loaded; with the stems withheld, each family that needs them is
//! never offered and the planner's choice still passes the gates.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_audit::audition::Auditioner;
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::stems::{Stem, StemAudio};
use dj_core::transition::{AcapellaDirection, TemplateKind};
use dj_engine::{EngineError, MediaLibrary, StemBuffers, TrackBuffer};
use dj_fixtures::FixtureSpec;
use dj_planner::{PlacedTransition, PlanTrack, Planner, SetPlan, SetState, Step, compile};

/// A part is sounding above this, dBFS (0.1 s RMS).
const ON_DB: f64 = -45.0;
/// A part is silent below this, dBFS.
const OFF_DB: f64 = -70.0;
/// Output seconds per measured block.
const BLOCK_S: f64 = 0.1;

struct Song {
    id: TrackId,
    stems: StemAudio,
    audio: Arc<TrackBuffer>,
    track: PlanTrack,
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
    }
}

/// `name`'s spec, renamed `as_name`, with another seed and key (a second song in the same
/// style and tempo).
fn variant(name: &str, as_name: &str, seed: u64, tonic: i32) -> FixtureSpec {
    let mut spec = dj_fixtures::find(name).unwrap();
    spec.name = as_name.to_owned();
    spec.seed = seed;
    if let Some(k) = spec.key.as_mut() {
        k.tonic = dj_core::music::PitchClass::wrapping(tonic);
    }
    spec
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

/// Per 0.1 s block from `from_s`, the dBFS of each song's each stem through `timeline`.
struct Parts {
    from_s: f64,
    /// `[song][stem in Stem::ALL order][block]`.
    db: Vec<Vec<Vec<f64>>>,
}

impl Parts {
    fn of(
        config: &Config,
        songs: &[&Song],
        timeline: &dj_core::timeline::Timeline,
        (from_s, to_s): (f64, f64),
    ) -> Self {
        let sr = config.engine.sample_rate_hz;
        let frames = (to_s * f64::from(sr)) as usize;
        let mut db = Vec::new();
        for k in 0..songs.len() {
            let mut per = Vec::new();
            for stem in Stem::ALL {
                let mut media = MediaLibrary::new();
                for (j, other) in songs.iter().enumerate() {
                    let keep = (j == k).then_some(stem);
                    let stems = only(&other.stems, keep);
                    media.insert(other.id, mix_of(&stems, sr));
                    media.insert_stems(other.id, StemBuffers::from_audio(&stems, sr).unwrap());
                }
                let out =
                    dj_engine::render(&config.engine, &media, timeline.clone(), Vec::new(), frames)
                        .unwrap();
                let n = (BLOCK_S * f64::from(sr)) as usize;
                let first = (from_s * f64::from(sr)) as usize;
                let blocks: Vec<f64> = out.left[first..frames]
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
                    .collect();
                per.push(blocks);
            }
            db.push(per);
        }
        Self { from_s, db }
    }

    fn level(&self, song: usize, stem: Stem, t: f64) -> f64 {
        let k = Stem::ALL.iter().position(|s| *s == stem).unwrap();
        let i = ((t - self.from_s) / BLOCK_S).floor().max(0.0) as usize;
        self.db[song][k][i.min(self.db[song][k].len() - 1)]
    }

    fn on(&self, song: usize, stem: Stem, t: f64) -> bool {
        self.level(song, stem, t) > ON_DB
    }

    fn off(&self, song: usize, stem: Stem, t: f64) -> bool {
        self.level(song, stem, t) < OFF_DB
    }

    /// Block starts in `from..to` (output seconds).
    fn times(&self, from: f64, to: f64) -> Vec<f64> {
        let n = ((to - from) / BLOCK_S).floor().max(0.0) as usize;
        (0..n).map(|i| from + i as f64 * BLOCK_S).collect()
    }
}

struct Pair {
    config: Config,
    songs: [Song; 2],
    planner: Planner,
    state: SetState,
    plan: SetPlan,
}

fn pair(a: &FixtureSpec, b: &FixtureSpec) -> Pair {
    let config = config();
    let songs = [song(a, &config), song(b, &config)];
    let planner = Planner::new(songs.iter().map(|s| s.track.clone()).collect(), &config);
    let plan = planner.begin(Some(songs[0].id)).unwrap();
    let state = SetState {
        history: vec![plan.first],
        current_pitch: 0,
        current_free_from_s: plan.first_start_s,
        set_length: 2,
        recent: Vec::new(),
        seed: 1,
    };
    Pair {
        config,
        songs,
        planner,
        state,
        plan,
    }
}

impl Pair {
    /// The cheapest option of `template` (and `direction`, for an acapella bridge).
    fn option(&self, template: TemplateKind, direction: Option<AcapellaDirection>) -> Option<Step> {
        self.planner
            .options(&self.state, self.songs[1].id)
            .unwrap()
            .into_iter()
            .filter(|s| s.transition.template == template)
            .filter(|s| direction.is_none() || s.transition.params.acapella == direction)
            .min_by(|x, y| x.cost.total_cmp(&y.cost))
    }

    fn compiled(&self, step: &Step) -> (dj_core::timeline::Timeline, PlacedTransition) {
        let plan = SetPlan {
            steps: vec![step.clone()],
            ..self.plan.clone()
        };
        let c = compile(&self.planner, &plan, &self.config).unwrap();
        (c.timeline, c.transitions[0].clone())
    }

    /// Each part of `step` rendered alone, from a bar before the pivot to a bar after the
    /// overlap; with the transition placed.
    fn parts(&self, step: &Step) -> (Parts, PlacedTransition) {
        let (timeline, placed) = self.compiled(step);
        let parts = Parts::of(
            &self.config,
            &[&self.songs[0], &self.songs[1]],
            &timeline,
            (placed.pivot_s - 4.0, placed.end_s + 4.0),
        );
        (parts, placed)
    }

    /// The audition's scorecard of `step`, the stems loaded when `stems`.
    fn scorecard(&self, step: &Step, stems: bool) -> dj_audit::Scorecard {
        let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = self
            .songs
            .iter()
            .map(|s| (s.id, s.track.analysis().unwrap()))
            .collect();
        let lines: HashMap<TrackId, Vec<(f64, f64)>> = self
            .songs
            .iter()
            .map(|s| (s.id, s.track.vocal_lines.as_deref().unwrap().to_vec()))
            .collect();
        let media: HashMap<TrackId, Arc<TrackBuffer>> = self
            .songs
            .iter()
            .map(|s| (s.id, Arc::clone(&s.audio)))
            .collect();
        let sr = self.config.engine.sample_rate_hz;
        let held: HashMap<TrackId, StemBuffers> = self
            .songs
            .iter()
            .map(|s| (s.id, StemBuffers::from_audio(&s.stems, sr).unwrap()))
            .collect();
        let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            media
                .get(&id)
                .cloned()
                .ok_or_else(|| EngineError::Load(format!("{id}")))
        };
        let mut auditioner = Auditioner::new(&self.config, &analyses, &lines);
        if stems {
            let ids: HashSet<TrackId> = self.songs.iter().map(|s| s.id).collect();
            auditioner = auditioner.with_stems(
                Box::new(move |id, _mix, _spans| Ok(held.get(&id).cloned())),
                ids,
            );
        }
        auditioner
            .render(&self.planner, &self.plan, step, &mut load)
            .unwrap()
            .unwrap()
            .scorecard
    }
}

/// `name` at `bpm`, renamed.
fn at_bpm(name: &str, bpm: f64) -> FixtureSpec {
    let mut s = dj_fixtures::find(name).unwrap();
    s.tempo.start_bpm = bpm;
    s.name = format!("{name}_at_{bpm}");
    s
}

/// Blocks of `parts` in `from..to` where `test` holds, out of all.
fn count(parts: &Parts, (from, to): (f64, f64), test: impl Fn(f64) -> bool) -> (usize, usize) {
    let t = parts.times(from, to);
    (t.iter().filter(|&&x| test(x)).count(), t.len())
}

/// Blocks in `from..to` where both songs play `stem`, away from `marks` (output seconds; a
/// beat either side of each is a handover).
fn both(parts: &Parts, stem: Stem, (from, to): (f64, f64), marks: &[f64], beat_s: f64) -> usize {
    parts
        .times(from, to)
        .into_iter()
        .filter(|&t| marks.iter().all(|&m| (t - m).abs() > beat_s + BLOCK_S))
        .filter(|&t| parts.on(0, stem, t) && parts.on(1, stem, t))
        .count()
}

impl Pair {
    /// `step`'s parts, its placement and its master-beat clock; with its S6 through the
    /// audition with the stems loaded held to the gate.
    fn measured(&self, step: &Step) -> (Parts, PlacedTransition, impl Fn(f64) -> f64) {
        let card = self.scorecard(step, true);
        let gate = dj_audit::Gates::default().vocal_clash_bars;
        let clash = card.vocal_clash_bars.unwrap_or(0.0);
        println!(
            "{}: S6 {clash:.2} bars, failures {:?}",
            step.transition.variant(),
            card.failures
        );
        assert!(
            clash <= gate,
            "{}: S6 {clash} bars",
            step.transition.variant()
        );
        let (parts, placed) = self.parts(step);
        let (p0, p1, len) = (
            placed.pivot_s,
            placed.outgoing_end_s,
            f64::from(step.transition.length_beats),
        );
        (parts, placed, move |m: f64| p0 + m * (p1 - p0) / len)
    }
}

/// Two pop songs at 118 (the second another seed, in the dominant key), three minutes each.
fn pops() -> Pair {
    let a = dj_fixtures::find("pop_hook_first_118")
        .unwrap()
        .at_length(180.0);
    let b = variant("pop_hook_first_118", "pop_b_118", 4242, 9).at_length(180.0);
    pair(&a, &b)
}

#[test]
fn a_vocal_safe_blend_never_lets_two_vocals_sing() {
    let p = pops();
    let step = p.option(TemplateKind::VocalSafeBlend, None).unwrap();
    let (parts, placed, _) = p.measured(&step);
    let window = (placed.pivot_s, placed.outgoing_end_s);
    let (clash, n) = count(&parts, window, |x| {
        parts.on(0, Stem::Vocals, x) && parts.on(1, Stem::Vocals, x)
    });
    assert_eq!(clash, 0, "both vocals in {clash} of {n} blocks");
    // B's drums come first; its vocal later, and it does come in.
    let first = |stem: Stem| {
        parts
            .times(window.0, window.1)
            .into_iter()
            .find(|&x| parts.on(1, stem, x))
    };
    let (drums, vocal) = (first(Stem::Drums).unwrap(), first(Stem::Vocals).unwrap());
    assert!(vocal > drums + 4.0, "drums {drums}, vocal {vocal}");
}

#[test]
fn a_part_swap_plays_each_part_from_one_song_at_a_time() {
    let p = pops();
    let step = p.option(TemplateKind::PartSwap, None).unwrap();
    let (parts, placed, t) = p.measured(&step);
    let len = f64::from(step.transition.length_beats);
    let beat_s = t(1.0) - t(0.0);
    let window = (placed.pivot_s, placed.outgoing_end_s);
    // Each part from both songs only while it changes hands: the drums over the first bar,
    // the bass over half a beat, the music over a beat; the vocals never.
    let blocks = |beats: f64| (beats * beat_s / BLOCK_S).ceil() as usize + 2;
    for (stem, most) in [
        (Stem::Drums, blocks(4.0)),
        (Stem::Bass, blocks(0.5)),
        (Stem::Other, blocks(1.0)),
        (Stem::Vocals, 0),
    ] {
        let n = both(&parts, stem, window, &[], 0.0);
        assert!(
            n <= most,
            "{stem:?} from both songs in {n} blocks (most {most})"
        );
    }
    // A's drums are gone after the first bar; B's carry the beat.
    let (a_drums, n) = count(&parts, (t(5.0), t(len - 1.0)), |x| {
        parts.on(0, Stem::Drums, x)
    });
    let (b_drums, _) = count(&parts, (t(5.0), t(len - 1.0)), |x| {
        parts.on(1, Stem::Drums, x)
    });
    assert_eq!(a_drums, 0);
    assert!(b_drums * 2 >= n, "B's drums in {b_drums} of {n} blocks");
}

#[test]
fn a_drums_bridge_leaves_only_the_outgoing_drums_under_the_incoming_music() {
    let p = pops();
    let step = p.option(TemplateKind::DrumsBridge, None).unwrap();
    let (parts, _placed, t) = p.measured(&step);
    let len = f64::from(step.transition.length_beats);
    let bridge = (t(len / 2.0 + 0.5), t(len - 1.0) - BLOCK_S);
    // No pitched part of the bridging song, none of the other's drums; the bridging drums on.
    for stem in [Stem::Bass, Stem::Other, Stem::Vocals] {
        let (n, of) = count(&parts, bridge, |x| !parts.off(0, stem, x));
        assert_eq!(n, 0, "A's {stem:?} audible in {n} of {of} blocks");
    }
    let (n, of) = count(&parts, bridge, |x| !parts.off(1, Stem::Drums, x));
    assert_eq!(n, 0, "B's drums audible in {n} of {of} blocks");
    let (on, of) = count(&parts, bridge, |x| parts.on(0, Stem::Drums, x));
    assert!(on * 2 >= of, "A's drums in {on} of {of} blocks");
    let (music, _) = count(&parts, bridge, |x| parts.on(1, Stem::Other, x));
    assert!(music > 0, "B's music never in");
}

/// The acapella bridge `step` of `p`: exactly one vocal at a time; across `bridge` (master
/// beats) one song (`singer`) sings over the other's drums, and the singer's music is out.
fn acapella(p: &Pair, step: &Step, singer: usize, bridge: (f64, f64)) {
    let (parts, placed, t) = p.measured(step);
    let window = (placed.pivot_s, placed.outgoing_end_s);
    let (clash, n) = count(&parts, window, |x| {
        parts.on(0, Stem::Vocals, x) && parts.on(1, Stem::Vocals, x)
    });
    assert_eq!(clash, 0, "both vocals in {clash} of {n} blocks");
    let other = 1 - singer;
    let span = (t(bridge.0), t(bridge.1));
    let (sings, of) = count(&parts, span, |x| parts.on(singer, Stem::Vocals, x));
    assert!(
        sings * 2 >= of,
        "the bridging vocal in {sings} of {of} blocks"
    );
    for stem in [Stem::Drums, Stem::Bass, Stem::Other] {
        let (n, of) = count(&parts, span, |x| !parts.off(singer, stem, x));
        assert_eq!(n, 0, "the singer's {stem:?} in {n} of {of} blocks");
    }
    let (n, _) = count(&parts, span, |x| !parts.off(other, Stem::Vocals, x));
    assert_eq!(n, 0, "the other vocal in {n} blocks");
    let (drums, of) = count(&parts, span, |x| parts.on(other, Stem::Drums, x));
    assert!(
        drums * 2 >= of,
        "the other song's drums in {drums} of {of} blocks"
    );
}

#[test]
fn an_outgoing_acapella_bridge_sings_the_outgoing_vocal_over_the_incoming_beat() {
    let p = pops();
    let step = p
        .option(
            TemplateKind::AcapellaBridge,
            Some(AcapellaDirection::Outgoing),
        )
        .unwrap();
    let len = f64::from(step.transition.length_beats);
    // A's line runs on from the middle for at least two beats.
    acapella(&p, &step, 0, (len / 2.0 + 0.5, len / 2.0 + 2.0));
}

#[test]
fn an_incoming_acapella_bridge_sings_the_incoming_vocal_over_the_outgoing_beat() {
    // An instrumental at the pop song's tempo, then the pop song.
    let p = pair(
        &at_bpm("house_124_am", 118.0),
        &dj_fixtures::find("pop_hook_first_118").unwrap(),
    );
    let step = p
        .option(
            TemplateKind::AcapellaBridge,
            Some(AcapellaDirection::Incoming),
        )
        .unwrap();
    let len = f64::from(step.transition.length_beats);
    acapella(&p, &step, 1, (1.0, len / 2.0 - 1.5));
}

#[test]
fn half_and_double_time_never_play_two_grooves() {
    // 96 against 192: B's beat runs twice as fast as A's.
    let p = pair(
        &at_bpm("pop_hook_first_118", 96.0),
        &at_bpm("house_124_am", 192.0),
    );
    let step = p.option(TemplateKind::HalfDoubleTime, None).unwrap();
    let dj_core::transition::TempoPlan::Synced { beats_ratio, .. } = step.transition.tempo else {
        panic!("not synced");
    };
    assert!((beats_ratio - 1.0).abs() > 0.4, "ratio {beats_ratio}");
    let (parts, placed, t) = p.measured(&step);
    let beat_s = t(1.0) - t(0.0);
    let window = (placed.pivot_s, placed.outgoing_end_s);
    // One handover of the drums, over a beat.
    let n = both(&parts, Stem::Drums, window, &[], 0.0);
    assert!(
        n as f64 * BLOCK_S <= beat_s + 2.0 * BLOCK_S,
        "both grooves for {n} blocks"
    );
    let (b_drums, _) = count(&parts, window, |x| parts.on(1, Stem::Drums, x));
    assert!(b_drums > 0, "B's drums never in");
}

#[test]
fn a_vocal_only_echo_out_echoes_the_vocal_alone() {
    let p = pops();
    let step = p
        .planner
        .options(&p.state, p.songs[1].id)
        .unwrap()
        .into_iter()
        .find(|s| s.transition.params.echo.is_some_and(|e| e.vocal_only))
        .unwrap();
    let (parts, placed, _t) = p.measured(&step);
    // From the pivot on, A's dry signal is gone; what rings in the echo's tail is its vocal,
    // the instrumental (fed to the echo only while it left over the build) far under it.
    let tail = (placed.pivot_s + 2.0 * BLOCK_S, placed.pivot_s + 2.0);
    let power = |stem: Stem| -> f64 {
        let t = parts.times(tail.0, tail.1);
        let sum: f64 = t
            .iter()
            .map(|&x| 10f64.powf(parts.level(0, stem, x) / 10.0))
            .sum();
        10.0 * (sum / t.len() as f64).max(1e-20).log10()
    };
    let vocal = power(Stem::Vocals);
    assert!(vocal > ON_DB, "the echo of A's vocal at {vocal:.1} dBFS");
    for stem in [Stem::Drums, Stem::Bass, Stem::Other] {
        let level = power(stem);
        println!("tail: vocal {vocal:.1} dBFS, {stem:?} {level:.1} dBFS");
        assert!(
            level < vocal - 12.0,
            "A's {stem:?} at {level:.1} dBFS in the tail, the vocal at {vocal:.1}"
        );
    }
}

#[test]
fn without_stems_the_families_that_need_them_are_never_offered_and_the_choice_passes() {
    // Two club tracks the planner mixes within every gate (TX-04's audition test).
    let mut p = pair(
        &dj_fixtures::find("house_124_am").unwrap(),
        &dj_fixtures::find("house_48k_124").unwrap(),
    );
    let offered = |p: &Pair| -> Vec<Step> { p.planner.options(&p.state, p.songs[1].id).unwrap() };
    assert!(
        offered(&p)
            .iter()
            .any(|s| s.transition.template.needs_stems()),
        "with stems, a family that needs them is offered"
    );
    for s in &p.songs {
        p.planner.set_stems(s.id, false);
    }
    for s in &offered(&p) {
        assert!(
            !s.transition.template.needs_stems()
                && !s.transition.params.echo.is_some_and(|e| e.vocal_only),
            "{} offered without stems",
            s.transition.variant()
        );
    }
    let step = p.planner.next(&p.state).unwrap();
    let card = p.scorecard(&step, false);
    println!(
        "without stems: {}: failures {:?}",
        step.transition.variant(),
        card.failures
    );
    assert!(card.failures.is_empty(), "{:?}", card.failures);
}

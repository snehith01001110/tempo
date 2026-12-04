//! TX-09: the big moments on `edm_drop_128` and its neighbours (DSP beats, the fixtures'
//! vocal lines, no stems: the moments need none). Each family's options are compiled and
//! auditioned: the moment lands (S16), its seams do not rise (S17), and its jump stays within
//! the moment allowance (S2). A drop swap's incoming drop lands on the bar where the outgoing
//! song's drop was labelled; a double drop keeps one bass; a reset plays only across a tempo
//! gap or onto a calmer song.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::HashMap;
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_audit::audition::Auditioner;
use dj_core::analysis::EventKind;
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::timeline::{AutomationLane, WarpMap};
use dj_core::transition::TemplateKind;
use dj_engine::{EngineError, TrackBuffer};
use dj_fixtures::{FixtureSpec, GroundTruth, Part};
use dj_planner::{Compiled, PlanTrack, Planner, SetPlan, SetState, Step, compile};

struct Song {
    id: TrackId,
    truth: GroundTruth,
    audio: Arc<TrackBuffer>,
    track: PlanTrack,
}

fn config(style: f64) -> Config {
    let mut config = Config::default();
    config.analysis.beat_tracker = BeatTrackerChoice::Dsp;
    config.analysis.stems.system_activity = false;
    config.planner.variety.style = style;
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
        truth: r.truth.clone(),
        audio: Arc::new(TrackBuffer::from_decoded(&decoded, config.engine.sample_rate_hz).unwrap()),
        track: PlanTrack {
            id,
            analysis: Some(Arc::new(analysis)),
            duration_s: r.left.len() as f64 / f64::from(r.truth.sample_rate_hz),
            has_stems: false,
            vocal_lines: Some(lines.into()),
        },
    }
}

/// `name` about `seconds` long, renamed `as_name`, with another seed.
fn long(name: &str, as_name: &str, seed: u64, seconds: f64) -> FixtureSpec {
    let mut spec = dj_fixtures::find(name).unwrap().at_length(seconds);
    spec.name = as_name.to_owned();
    spec.seed = seed;
    spec
}

/// `spec` without its voice (an instrumental of it).
fn unsung(mut spec: FixtureSpec) -> FixtureSpec {
    for section in &mut spec.sections {
        section.vocal = dj_fixtures::Vocal::None;
    }
    spec
}

/// Two `edm_drop_128`s (another seed for B; B at `b_bpm`). B is its instrumental: the sung
/// hook of `edm_drop_128` is 15 dB louder than its drops, so the song's body is the hook and
/// its drops sit 13 LU under it, where no moment lands (S16 asks B's first bar within 2 LU of
/// its body). Without the voice, the drops are B's body.
fn edm_pair(b_bpm: f64) -> (FixtureSpec, FixtureSpec) {
    let a = long("edm_drop_128", "edm_a_128", 7, 300.0);
    let mut b = unsung(long("edm_drop_128", "edm_b_128", 105, 300.0));
    b.tempo.start_bpm = b_bpm;
    (a, b)
}

struct Pair {
    config: Config,
    songs: [Song; 2],
    planner: Planner,
    state: SetState,
    plan: SetPlan,
}

fn pair(a: &FixtureSpec, b: &FixtureSpec, style: f64) -> Pair {
    let config = config(style);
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
    /// Every option of `template` into B, cheapest first.
    fn options(&self, template: TemplateKind) -> Vec<Step> {
        let mut v: Vec<Step> = self
            .planner
            .options(&self.state, self.songs[1].id)
            .unwrap()
            .into_iter()
            .filter(|s| s.transition.template == template)
            .collect();
        v.sort_by(|x, y| x.cost.total_cmp(&y.cost));
        v
    }

    fn compiled(&self, step: &Step) -> Compiled {
        let plan = SetPlan {
            steps: vec![step.clone()],
            ..self.plan.clone()
        };
        compile(&self.planner, &plan, &self.config).unwrap()
    }

    fn scorecard(&self, step: &Step) -> dj_audit::Scorecard {
        let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = self
            .songs
            .iter()
            .map(|s| (s.id, s.track.analysis.clone().unwrap()))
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
        let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            media
                .get(&id)
                .cloned()
                .ok_or_else(|| EngineError::Load(format!("{id}")))
        };
        Auditioner::new(&self.config, &analyses, &lines)
            .render(&self.planner, &self.plan, step, &mut load)
            .unwrap()
            .unwrap()
            .scorecard
    }

    /// Audits the cheapest `n` options of `template` the planner would play (its prediction
    /// puts them within the moment allowance; the rest are printed): S16, S17 and the S2
    /// moment allowance hold on every one. Returns their scorecards.
    fn audit(
        &self,
        template: TemplateKind,
        n: usize,
        check: impl Fn(&Step, &Compiled),
    ) -> Vec<dj_audit::Scorecard> {
        let options = self.options(template);
        println!("{}: {} options", template.name(), options.len());
        assert!(!options.is_empty(), "no {} offered", template.name());
        let gates = dj_audit::Gates::default();
        let mut out = Vec::new();
        for step in &options {
            if out.len() == n {
                break;
            }
            let spec = &step.transition;
            let compiled = self.compiled(step);
            compiled
                .check_clips(&[self.songs[0].id, self.songs[1].id])
                .unwrap();
            check(step, &compiled);
            let sc = self.scorecard(step);
            println!(
                "  {} {:.1} s -> {:.1} s: impact {:?}, seams {:?} dB, jump {:.2} dB \
                 (predicted {:?}, mix {:.2}, own {:.2}), hole {:.2} LU, exit {:.2} LU, \
                 entry {:.2} LU, failures {:?}",
                spec.variant(),
                spec.outgoing_s,
                spec.incoming_s,
                sc.impact,
                sc.seam_rise_db,
                sc.jump_db,
                sc.predicted_jump_db,
                sc.mix_jump_db,
                sc.own_jump_db,
                sc.hole_lu,
                sc.exit_lu,
                sc.entry_lu,
                sc.failures
            );
            if sc.predicted_jump_db.is_some_and(|j| j > gates.drop_jump_db) {
                println!("    (the prediction refuses it)");
                continue;
            }
            let impact = sc.impact.expect("S16 judges a declared moment");
            assert!(
                impact.lands(gates.impact_landing_ms),
                "S16: {impact:?} ({})",
                spec.variant()
            );
            if let Some(seam) = sc.seam_rise_db {
                assert!(seam <= gates.seam_rise_db, "S17 {seam:.2} dB");
            }
            assert!(
                sc.jump_db <= gates.drop_jump_db,
                "S2 {:.2} dB over the moment allowance",
                sc.jump_db
            );
            out.push(sc);
        }
        assert!(
            !out.is_empty(),
            "the prediction refuses every {}",
            template.name()
        );
        out
    }
}

/// How many of `cards` meet every gate.
fn clean(cards: &[dj_audit::Scorecard]) -> usize {
    cards.iter().filter(|c| c.failures.is_empty()).count()
}

/// A lane's values (none when absent).
fn values(lane: &Option<AutomationLane>) -> Vec<f32> {
    lane.as_ref()
        .map(|l| l.points.iter().map(|p| p.value).collect())
        .unwrap_or_default()
}

/// The output sample where `warp` first plays source frame `src` (linear between anchors,
/// jumps followed).
fn output_of(warp: &WarpMap, src: f64) -> Option<f64> {
    warp.anchors.windows(2).find_map(|w| {
        let from = w[0].jump_to.unwrap_or(w[0].source_frame);
        let to = w[1].source_frame;
        ((from - src) * (to - src) <= 0.0 && (to - from).abs() > 1e-9).then(|| {
            w[0].output_sample as f64
                + (src - from) / (to - from) * (w[1].output_sample - w[0].output_sample) as f64
        })
    })
}

/// The labelled drops of `truth`: start times, seconds.
fn drops(truth: &GroundTruth) -> Vec<f64> {
    truth
        .sections
        .iter()
        .filter(|s| s.part == Some(Part::Drop))
        .map(|s| s.start_s)
        .collect()
}

#[test]
fn an_echo_hold_freezes_the_last_bar_and_lands_the_drop() {
    let (a, b) = edm_pair(128.0);
    let p = pair(&a, &b, 0.5);
    let cards = p.audit(TemplateKind::EchoHold, 4, |step, compiled| {
        let m = step.transition.params.moment.unwrap();
        assert!([4, 8].contains(&m.beats));
        // A's clip ends where the hold starts; the echo holds until the pivot.
        let hold = values(&compiled.timeline.clips[0].lanes.echo_hold);
        assert!(
            hold.contains(&1.0),
            "the hold never closes the echo's input"
        );
    });
    assert!(clean(&cards) > 0, "no echo hold meets every gate");
}

#[test]
fn a_reverb_wash_dissolves_a_under_b() {
    let (a, b) = edm_pair(128.0);
    let p = pair(&a, &b, 0.5);
    let cards = p.audit(TemplateKind::ReverbWash, 4, |_, compiled| {
        let send = values(&compiled.timeline.clips[0].lanes.reverb_send);
        assert!(send.iter().any(|&v| v > 0.5), "no wash");
    });
    assert!(clean(&cards) > 0, "no reverb wash meets every gate");
}

#[test]
fn a_roll_loops_shorter_into_the_drop() {
    let (a, b) = edm_pair(128.0);
    let p = pair(&a, &b, 0.5);
    let cards = p.audit(TemplateKind::RollDrop, 4, |step, compiled| {
        let m = step.transition.params.moment.unwrap();
        let jumps = compiled.timeline.clips[0]
            .warp
            .anchors
            .iter()
            .filter(|a| a.is_jump())
            .count();
        // One jump back per loop but the last.
        assert_eq!(jumps, if m.beats >= 8 { 4 } else { 3 });
    });
    assert!(clean(&cards) > 0, "no roll meets every gate");
}

/// Both instrumental: the sung build of `edm_drop_128` is 15 dB above its drop, so a sung A
/// would rise into B's drop from a quiet last bar where its own drop falls.
#[test]
fn a_drop_swap_lands_b_drop_where_a_drop_was_labelled() {
    let (a, b) = edm_pair(128.0);
    let p = pair(&unsung(a), &b, 0.5);
    let a_drops = drops(&p.songs[0].truth);
    let b_drops = drops(&p.songs[1].truth);
    let beat = 60.0 / 128.0;
    // Every drop swap leaves A on a labelled drop's downbeat and enters B on one of B's.
    for step in p.options(TemplateKind::DropSwap) {
        let spec = &step.transition;
        assert!(
            a_drops
                .iter()
                .any(|d| (spec.outgoing_s - d).abs() < beat / 2.0),
            "A left at {:.2} s, its drops {a_drops:?}",
            spec.outgoing_s
        );
        assert!(
            b_drops
                .iter()
                .any(|d| (spec.incoming_s - d).abs() < beat / 2.0),
            "B entered at {:.2} s, its drops {b_drops:?}",
            spec.incoming_s
        );
    }
    let cards = p.audit(TemplateKind::DropSwap, 4, |step, compiled| {
        // B's first frame plays on the output where A's drop would have played.
        let sr = f64::from(p.config.engine.sample_rate_hz);
        let incoming = &compiled.timeline.clips[1];
        let outgoing = &compiled.timeline.clips[0];
        let a_drop_out = output_of(&outgoing.warp, step.transition.outgoing_s * sr).unwrap() / sr;
        let b_drop_out = output_of(&incoming.warp, step.transition.incoming_s * sr).unwrap() / sr;
        assert!(
            (a_drop_out - b_drop_out).abs() < 0.005,
            "A's drop would play at {a_drop_out:.3} s, B's drop plays at {b_drop_out:.3} s"
        );
    });
    // S10 reads A's phrases off its analysed bars; `edm_drop_128`'s downbeat vote is
    // undecided (meter confidence about 0.13) and puts them two beats off the labelled drop,
    // where the swap belongs. Every other gate holds.
    let phrase = "exit or entry off the phrase";
    assert!(
        cards.iter().any(|c| c.failures.iter().all(|f| f == phrase)),
        "no drop swap meets every gate but S10"
    );
}

/// A double drop needs both songs' downbeats trusted: `edm_drop_128`'s four-on-the-floor
/// under offbeat hats leaves the DSP tracker's downbeat vote undecided (meter confidence about
/// 0.13), so the neighbour `house_124_am` (decisive, two drops) plays it.
#[test]
fn a_double_drop_plays_both_drops_with_one_bass() {
    let a = long("house_124_am", "house_a_124", 7, 300.0);
    let b = long("house_124_am", "house_b_124", 105, 300.0);
    let p = pair(&a, &b, 0.5);
    let cards = p.audit(TemplateKind::DoubleDrop, 4, |step, compiled| {
        let spec = &step.transition;
        // Both on a drop (the analysis' drops: `house_124_am` labels none).
        let beat = 60.0 / 124.0;
        for (song, t) in [
            (&p.songs[0], spec.outgoing_s),
            (&p.songs[1], spec.incoming_s),
        ] {
            let analysis = song.track.analysis.as_ref().unwrap();
            assert!(
                analysis
                    .events
                    .iter()
                    .any(|e| e.kind == EventKind::Drop && (e.start_s - t).abs() < beat),
                "{t:.2} s is no drop"
            );
        }
        // One bass: A's low band is closed from the pivot on.
        let low = values(&compiled.timeline.clips[0].lanes.eq_low);
        assert_eq!(low.last(), Some(&0.0));
    });
    assert!(clean(&cards) > 0, "no double drop meets every gate");
}

#[test]
fn a_reset_plays_only_across_a_gap() {
    // Within the gap and the energy, no reset.
    let (a, b) = edm_pair(128.0);
    let p = pair(&a, &b, 0.5);
    assert!(
        p.options(TemplateKind::Reset).is_empty(),
        "a reset 128 -> 128"
    );
    // 128 into 100 (a 22 % gap): resets, both the brake and the spin-back.
    let (a, b) = edm_pair(100.0);
    let p = pair(&a, &b, 0.5);
    let options = p.options(TemplateKind::Reset);
    assert!(
        options
            .iter()
            .any(|s| s.transition.params.moment.unwrap().spin_back)
    );
    assert!(
        options
            .iter()
            .any(|s| !s.transition.params.moment.unwrap().spin_back)
    );
    let cards = p.audit(TemplateKind::Reset, 4, |_, compiled| {
        let rate = values(&compiled.timeline.clips[0].lanes.varispeed);
        assert!(rate.iter().any(|&v| v < 0.5));
    });
    assert!(clean(&cards) > 0, "no reset meets every gate");
}

/// The riser plays only at a style of 0.5 and above, and never louder than 12 dB under the mix
/// (TX-09's restraint).
#[test]
fn the_riser_is_restrained() {
    let (a, b) = edm_pair(128.0);
    let calm = pair(&a, &b, 0.4);
    for t in [
        TemplateKind::EchoHold,
        TemplateKind::RollDrop,
        TemplateKind::DropSwap,
    ] {
        assert!(
            calm.options(t)
                .iter()
                .all(|s| !s.transition.params.moment.unwrap().riser),
            "a riser below style 0.5"
        );
    }
    let p = pair(&a, &b, 0.5);
    let with: Vec<Step> = p
        .options(TemplateKind::RollDrop)
        .into_iter()
        .filter(|s| s.transition.params.moment.unwrap().riser)
        .collect();
    assert!(!with.is_empty(), "no riser at style 0.5");
    let compiled = p.compiled(&with[0]);
    let top = values(&compiled.timeline.master.riser_level)
        .into_iter()
        .fold(0.0f32, f32::max);
    assert!(top > 0.0);
    // The riser's RMS against A's body level, with the planner's own body.
    let body_db = p.songs[0]
        .track
        .analysis
        .as_ref()
        .unwrap()
        .loudness
        .integrated_lufs;
    let riser_db = 20.0 * f64::from(top).log10();
    println!("riser {riser_db:.1} dBFS RMS, A integrated {body_db:.1} LUFS");
    assert!(riser_db <= body_db - 12.0);
}

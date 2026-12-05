//! TX-08: tease and recall, and the loop-in, on the fixtures (DSP beats, the fixtures' exact
//! stems and vocal lines). A tease plays the incoming song's labelled hook under the outgoing
//! song, ends before its real entry, and the real entry lands on that hook or a phrase before
//! it; the set's clips keep the session's invariants with the song in it twice. A loop-in on
//! a song that opens at full band, like `pop_hook_first_118`, holds the beat (S7) and its
//! seams (S17). Every option is measured by the audition, its tease or loop included.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use dj_analysis::Analyzer;
use dj_audit::audition::Auditioner;
use dj_core::config::{BeatTrackerChoice, Config};
use dj_core::decode::DecodedAudio;
use dj_core::ids::{Digest, TrackId};
use dj_core::stems::StemAudio;
use dj_core::transition::{ClipRole, TemplateKind};
use dj_engine::{EngineError, StemBuffers, TrackBuffer};
use dj_fixtures::{FixtureSpec, GroundTruth, Part};
use dj_planner::{Compiled, PlanTrack, Planner, SetPlan, SetState, Step, compile};

struct Song {
    id: TrackId,
    truth: GroundTruth,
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

fn song(spec: &FixtureSpec, config: &Config, stems: bool) -> Song {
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
        stems: r.stems.clone(),
        audio: Arc::new(TrackBuffer::from_decoded(&decoded, config.engine.sample_rate_hz).unwrap()),
        track: {
            let mut t = PlanTrack::new(
                id,
                Some(Arc::new(analysis)),
                r.left.len() as f64 / f64::from(r.truth.sample_rate_hz),
            );
            t.has_stems = stems;
            t.vocal_lines = Some(lines.into());
            t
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

struct Pair {
    config: Config,
    songs: [Song; 2],
    planner: Planner,
    state: SetState,
    plan: SetPlan,
}

/// The outgoing song.
#[derive(Clone, Copy)]
enum Outgoing {
    /// House at 118 BPM in B's key: no voice.
    House,
    /// `pop_hook_first_118` made long, sung.
    Pop,
    /// The same without its voice.
    PopInstrumental,
}

/// `a` into `pop_hook_first_118` made long, with or without stems (and, unless `b_sings`, B
/// without its voice: an instrumental that opens straight at full band).
fn pair(stems: bool, a: Outgoing) -> Pair {
    pair_of(stems, a, true)
}

fn unsung(mut spec: FixtureSpec) -> FixtureSpec {
    for section in &mut spec.sections {
        section.vocal = dj_fixtures::Vocal::None;
    }
    spec
}

fn pair_of(stems: bool, a: Outgoing, b_sings: bool) -> Pair {
    let config = config();
    let a = match a {
        Outgoing::Pop => long("pop_hook_first_118", "pop_a_118", 7, 240.0),
        Outgoing::PopInstrumental => unsung(long("pop_hook_first_118", "pop_a_118", 7, 240.0)),
        Outgoing::House => {
            let mut a = long("house_124_am", "house_a_118", 7, 240.0);
            a.tempo.start_bpm = 118.0;
            a.key = dj_fixtures::find("pop_hook_first_118").unwrap().key;
            a
        }
    };
    let b = long("pop_hook_first_118", "pop_b_118", 105, 240.0);
    let b = if b_sings { b } else { unsung(b) };
    let songs = [song(&a, &config, stems), song(&b, &config, stems)];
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

    /// The audition's scorecard of `step`, the stems loaded when the songs have them.
    fn scorecard(&self, step: &Step) -> dj_audit::Scorecard {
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
        let mut load = |id: TrackId| -> Result<Arc<TrackBuffer>, EngineError> {
            media
                .get(&id)
                .cloned()
                .ok_or_else(|| EngineError::Load(format!("{id}")))
        };
        let mut auditioner = Auditioner::new(&self.config, &analyses, &lines);
        if self.songs[0].track.has_stems {
            let held: HashMap<TrackId, StemBuffers> = self
                .songs
                .iter()
                .map(|s| (s.id, StemBuffers::from_audio(&s.stems, sr).unwrap()))
                .collect();
            let ids: HashSet<TrackId> = self.songs.iter().map(|s| s.id).collect();
            auditioner = auditioner.with_stems(
                Box::new(move |id, _mix, _spans| Ok(held.get(&id).cloned())),
                ids,
            );
        }
        let r = auditioner
            .render(&self.planner, &self.plan, step, &mut load)
            .unwrap()
            .unwrap();
        r.scorecard
    }
}

/// The labelled hooks of `truth`: (start, end) in seconds.
fn hooks(truth: &GroundTruth) -> Vec<(f64, f64)> {
    truth
        .sections
        .iter()
        .filter(|s| s.part == Some(Part::Hook))
        .map(|s| (s.start_s, s.end_s))
        .collect()
}

/// The tease and recall, with B's stems (its vocal left out where A sings) and without (only
/// where the timing keeps the voices apart).
#[test]
fn a_tease_plays_the_hook_and_the_song_arrives_on_it() {
    for stems in [true, false] {
        let p = pair(stems, Outgoing::House);
        let options = p.options(TemplateKind::TeaseRecall);
        println!("stems {stems}: {} tease options", options.len());
        if !stems && options.is_empty() {
            // Without stems a tease needs A silent over it or unsung hook bars: none here.
            continue;
        }
        assert!(!options.is_empty(), "no tease offered with stems");
        let b = &p.songs[1];
        let beat_s = 60.0 / b.truth.bpm;
        let bar_s = 4.0 * beat_s;
        let labelled = hooks(&b.truth);
        let mut passed = 0;
        for step in options.iter().take(4) {
            let spec = &step.transition;
            let tease = spec.params.tease.unwrap();
            let compiled = p.compiled(step);
            let order = [p.songs[0].id, b.id];
            // The session's invariants, with the song in the set twice.
            compiled.check_clips(&order).unwrap();
            let clips = compiled.transition_clips(0);
            let roles: Vec<ClipRole> = clips.iter().map(|c| c.1).collect();
            assert_eq!(
                roles,
                vec![ClipRole::Outgoing, ClipRole::Incoming, ClipRole::Tease]
            );
            let (teased, entry) = (clips[2].0, clips[1].0);
            assert_eq!(teased.media.track_id, b.id);
            assert_eq!(
                teased.sources.is_none(),
                tease.vocal,
                "the vocal leaves only by its stem"
            );
            // The teased bars are the labelled hook.
            let sr = f64::from(p.config.engine.sample_rate_hz);
            let first = teased.warp.anchors.first().unwrap().source_frame / sr;
            let last = teased.warp.anchors.last().unwrap().source_frame / sr;
            assert!(
                labelled
                    .iter()
                    .any(|&(s, e)| first >= s - 0.05 && last <= e + 0.05),
                "teased {first:.2}..{last:.2} s, hooks {labelled:?}"
            );
            assert!(
                ((last - first) / bar_s - f64::from(tease.bars)).abs() < 0.1,
                "{} bars teased",
                (last - first) / bar_s
            );
            // It ends before the real entry, by its gap at least.
            let t_end = teased.warp.span().unwrap().1 as f64 / sr;
            let e_start = entry.warp.span().unwrap().0 as f64 / sr;
            let a_bar_s = 4.0 * 60.0 / p.songs[0].truth.bpm;
            assert!(t_end < e_start, "tease {t_end:.2} s, entry {e_start:.2} s");
            assert!(
                e_start - t_end >= f64::from(tease.gap_bars) * a_bar_s - 0.1,
                "gap {:.1} s for {} bars",
                e_start - t_end,
                tease.gap_bars
            );
            // The real entry is on a labelled hook, or a phrase (8 bars) before one.
            let to_hook = labelled
                .iter()
                .map(|&(s, _)| s - spec.incoming_s)
                .filter(|d| *d >= -0.05)
                .fold(f64::INFINITY, f64::min);
            assert!(
                to_hook <= 8.0 * bar_s + 0.05,
                "entry {:.2} s is {to_hook:.2} s before a hook",
                spec.incoming_s
            );
            let sc = p.scorecard(step);
            println!(
                "  {} at {:.1} s: hole {:.2} LU, jump {:.2} dB, beat {:?} ms, clash {:?} bars, \
                 failures {:?}",
                spec.variant(),
                spec.outgoing_s,
                sc.hole_lu,
                sc.jump_db,
                sc.beat_worst_ms,
                sc.vocal_clash_bars,
                sc.failures
            );
            if sc.failures.is_empty() {
                passed += 1;
            }
        }
        assert!(passed > 0, "no tease option meets every gate");
    }
}

/// A loop-in on a song that opens on its hook at full band: one bar loops under A, then the
/// song runs on, under an instrumental A. Every wrap is a jump in the warp map; the beat holds
/// (S7, judged where the loop's hits are clear enough: B's drums stem, its low end cut, is
/// judged when B is the instrumental) and the seams do not rise (S17). With stems the loop is
/// B's drums alone and B may sing; without them the whole bar loops, so B is the instrumental.
#[test]
fn a_loop_in_holds_the_beat_and_its_seams() {
    // (stems, B sings, S7 must judge): B's sung stems keep its drums under S7's hit floor.
    for (stems, b_sings, judge) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let p = pair_of(stems, Outgoing::PopInstrumental, b_sings);
        let options = p.options(TemplateKind::LoopIn);
        println!(
            "stems {stems}, B sings {b_sings}: {} loop-in options",
            options.len()
        );
        assert!(!options.is_empty(), "no loop-in offered");
        let mut passed = 0;
        let mut judged = 0;
        for step in options.iter().take(3) {
            let spec = &step.transition;
            let l = spec.params.loop_in.unwrap();
            let compiled = p.compiled(step);
            compiled
                .check_clips(&[p.songs[0].id, p.songs[1].id])
                .unwrap();
            let entry = &compiled.timeline.clips[1];
            let jumps = entry.warp.anchors.iter().filter(|a| a.is_jump()).count();
            assert_eq!(jumps as u32, l.passes - 1, "one jump per wrap");
            let sc = p.scorecard(step);
            println!(
                "  {} at {:.1} s: hits {:?} dB, beat median {:?} worst {:?} ms, seams {:?} dB, hole {:.2} LU, \
                 jump {:.2} dB, failures {:?}",
                spec.variant(),
                spec.outgoing_s,
                sc.beat_hits_db,
                sc.beat_median_ms,
                sc.beat_worst_ms,
                sc.seam_rise_db,
                sc.hole_lu,
                sc.jump_db,
                sc.failures
            );
            let gates = dj_audit::Gates::default();
            let seam = sc.seam_rise_db.expect("S17 measured on the loop's seams");
            assert!(seam <= gates.seam_rise_db, "S17 {seam:.2} dB");
            if let (Some(median), Some(worst)) = (sc.beat_median_ms, sc.beat_worst_ms) {
                judged += 1;
                assert!(worst <= gates.beat_worst_ms, "S7 worst bar {worst:.1} ms");
                assert!(median <= gates.beat_median_ms, "S7 median {median:.1} ms");
            }
            if sc.failures.is_empty() {
                passed += 1;
            }
        }
        assert!(passed > 0, "no loop-in option meets every gate");
        if judge {
            assert!(judged > 0, "S7 judged on no loop-in");
        }
    }
}

/// Without stems, between two songs that sing, a tease keeps B's voice (no stem to take it
/// out) and nothing in the timeline asks for a stem.
#[test]
fn without_stems_the_tease_keeps_the_voices_apart() {
    let p = pair(false, Outgoing::Pop);
    for step in p.options(TemplateKind::TeaseRecall) {
        assert!(step.transition.params.tease.unwrap().vocal);
        let compiled = p.compiled(&step);
        assert!(compiled.timeline.clips.iter().all(|c| c.sources.is_none()));
    }
}

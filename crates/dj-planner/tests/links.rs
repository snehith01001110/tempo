//! Links between songs (TX-11, ADR 0036): a linked candidate wins among equals and never
//! against a cleaner transition; a deliberate double gets past artist separation only as a
//! link; the record says which link and its words.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use dj_core::config::Config;
use dj_core::transition::LinkKind;
use dj_planner::{Planner, SetState, Step};
use support::*;

const BPM: f64 = 126.0;

fn state(from: &str, n: usize) -> SetState {
    SetState {
        history: vec![id(from)],
        current_pitch: 0,
        current_free_from_s: 0.0,
        set_length: n,
        recent: Vec::new(),
        seed: 0,
    }
}

/// A club track titled `title` by `artist`, at `tonic` minor.
fn song(name: &str, title: &str, artist: &str, tonic: i32) -> Synth {
    let mut s = Synth::club(name, BPM, tonic, true, 0.6);
    s.title = Some(title.to_owned());
    s.artist = Some(artist.to_owned());
    s
}

/// The configuration, looking one song ahead: these tests are about the step's own choice,
/// not the paths after it.
fn one_ahead() -> Config {
    let mut cfg = Config::default();
    cfg.planner.sequencing.lookahead_tracks = 1;
    cfg
}

fn next(lib: &[Synth], cfg: &Config) -> (Step, Vec<Step>) {
    let tracks = lib.iter().map(plan_track).collect();
    let planner = Planner::new(tracks, cfg);
    let (step, list) = planner.next_traced(&state("a", lib.len())).unwrap();
    (step, list.entries.into_iter().map(|e| e.step).collect())
}

/// Of two identical songs `x` and `y`, the one the planner takes when nothing tells them apart.
fn tie_winner(cfg: &Config) -> &'static str {
    let lib = [
        song("a", "Opening", "A", 9),
        song("x", "Plain", "X", 9),
        song("y", "Plain", "X", 9),
        song("c", "Filler", "C", 4),
    ];
    let (step, _) = next(&lib, cfg);
    if step.track == id("x") { "x" } else { "y" }
}

#[test]
fn a_linked_candidate_wins_among_equals() {
    let cfg = one_ahead();
    let winner = tie_winner(&cfg);
    let other = if winner == "x" { "y" } else { "x" };
    // The song that loses the tie shares "night" with the song playing; the other shares
    // nothing.
    let lib = [
        song("a", "Night Moves", "A", 9),
        song(winner, "Morning Drive", "X", 9),
        song(other, "Night Drive", "X", 9),
        song("c", "Filler", "C", 4),
    ];
    let (step, list) = next(&lib, &cfg);
    assert_eq!(step.track, id(other), "the linked song wins the tie");
    let link = step
        .transition
        .link
        .clone()
        .expect("the record names its link");
    assert_eq!(link.kind, LinkKind::TitleWord);
    assert_eq!(link.words, ["night"]);
    let bonus = cfg
        .planner
        .links
        .title_word_bonus
        .min(cfg.planner.links.max_bonus);
    assert!((step.parts.link + bonus).abs() < 1e-9, "{:?}", step.parts);
    assert!((step.parts.total() - step.cost).abs() < 1e-9);
    assert_eq!(step.parts.predicted_gates, 0.0);
    // The song it beat costs the bonus more, no more.
    let beaten = list.iter().find(|s| s.track == id(winner)).unwrap();
    assert!(beaten.transition.link.is_none());
    assert!((beaten.cost - step.cost - bonus).abs() < 1e-9);

    // Links off: the tie goes as before.
    let mut off = cfg.clone();
    off.planner.links.enabled = false;
    let (step, _) = next(&lib, &off);
    assert_eq!(step.track, id(winner));
    assert!(step.transition.link.is_none() && step.parts.link == 0.0);
}

#[test]
fn a_link_never_beats_a_cleaner_transition() {
    let cfg = one_ahead();
    let winner = tie_winner(&cfg);
    let other = if winner == "x" { "y" } else { "x" };
    // The song that would win the tie now shares "night", but its key clashes with the song
    // playing (a tritone away): the clean song without a link wins.
    let lib = [
        song("a", "Night Moves", "A", 9),
        song(winner, "Night Drive", "X", 3),
        song(other, "Morning Drive", "X", 9),
        song("c", "Filler", "C", 4),
    ];
    let (step, list) = next(&lib, &cfg);
    assert_eq!(step.track, id(other));
    assert!(step.transition.link.is_none());
    let linked = list.iter().find(|s| s.track == id(winner)).unwrap();
    // Either its transition is not clean (no link is used) or it is worse than the chosen
    // one by more than any link may take off.
    let before_bonus = linked.cost - linked.parts.link;
    assert!(
        linked.transition.link.is_none() || before_bonus - step.cost > cfg.planner.links.max_bonus,
        "{linked:?}"
    );
}

#[test]
fn a_deliberate_double_is_a_link_and_separation_holds_otherwise() {
    let cfg = one_ahead();
    // `b` is by the artist playing; `d` is the same song by another artist.
    let lib = [
        song("a", "First", "The Band", 9),
        song("b", "Second", "The Band", 9),
        song("d", "Second", "Other Act", 9),
        song("c", "Filler", "C", 4),
    ];
    let (step, _) = next(&lib, &cfg);
    assert_eq!(step.track, id("b"));
    let link = step.transition.link.clone().unwrap();
    assert_eq!(link.kind, LinkKind::Double);
    assert_eq!(link.words, ["The Band"]);

    // Without links, artist separation keeps `b` out.
    let mut off = cfg.clone();
    off.planner.links.enabled = false;
    let (step, list) = next(&lib, &off);
    assert_eq!(step.track, id("d"));
    assert!(list.iter().all(|s| s.track != id("b")));

    // Just after a double, no second one: `b` is not compared.
    let mut lib = lib.to_vec();
    lib.push(song("e", "Zero", "The Band", 9));
    let planner = Planner::new(lib.iter().map(plan_track).collect(), &cfg);
    let mut after = state("a", lib.len());
    after.history = vec![id("e"), id("a")];
    let (step, list) = planner.next_traced(&after).unwrap();
    assert_ne!(step.track, id("b"));
    assert!(list.entries.iter().all(|e| e.step.track != id("b")));
}

#[test]
fn sets_with_links_are_deterministic_and_every_link_is_clean() {
    let cfg = Config::default();
    let titles = [
        "Night Moves",
        "Night Drive",
        "City Lights",
        "Lights Down",
        "Drive Home",
        "Home Again",
        "Again Tonight",
        "Morning",
    ];
    let lib: Vec<Synth> = titles
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut s = Synth::club(
                &format!("t{i}"),
                [124.0, 126.0, 128.0][i % 3],
                [9, 4, 2, 9][i % 4],
                true,
                0.3 + 0.08 * i as f32,
            );
            s.title = Some((*t).to_owned());
            s.artist = Some(["P", "Q", "R", "P"][i % 4].to_owned());
            s
        })
        .collect();
    let plan = |lib: &[Synth]| {
        Planner::new(lib.iter().map(plan_track).collect(), &cfg)
            .plan_set(None, &[])
            .unwrap()
    };
    let first = plan(&lib);
    let mut reversed = lib.clone();
    reversed.reverse();
    assert_eq!(first, plan(&reversed));
    let mut links = 0;
    for s in &first.steps {
        if let Some(l) = &s.transition.link {
            links += 1;
            assert!(!l.words.is_empty() && l.words.len() <= 5);
            assert!(s.parts.link < 0.0 && s.parts.link >= -cfg.planner.links.max_bonus - 1e-12);
            assert_eq!(s.parts.predicted_gates, 0.0);
        } else {
            assert_eq!(s.parts.link, 0.0);
        }
    }
    assert!(links > 0, "a library of shared title words links somewhere");
}

/// TX-13: an audition names the move it chose with the link the short list gave it; the full
/// list predicts every option and may give the same move no link (an unpredicted option of the
/// pruned list carried one). The session still finds the move, and plays it with its name.
#[test]
fn an_auditioned_move_is_found_whatever_its_link() {
    let lib = [
        song("a", "Night Moves", "A", 9),
        song("b", "Night Drive", "B", 9),
        song("c", "Filler", "C", 4),
    ];
    let planner = Planner::new(lib.iter().map(plan_track).collect(), &one_ahead());
    let st = state("a", lib.len());
    let option = planner.options(&st, id("b")).unwrap().remove(0);
    for link in [
        None,
        Some(dj_core::transition::SongLink {
            kind: LinkKind::Double,
            words: vec!["A".into()],
        }),
    ] {
        let mut spec = option.transition.clone();
        spec.link = link;
        let found = planner
            .step_with(&st, &spec)
            .expect("the move is an option");
        assert_eq!(
            found.transition, spec,
            "played as auditioned, link included"
        );
    }
    // Another move is still not found.
    let mut other = option.transition.clone();
    other.outgoing_s += 1.0;
    assert!(planner.step_with(&st, &other).is_none());
}

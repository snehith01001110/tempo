//! The set scorecard (M10 plan section 4, ADR 0022): V1 to V8, over a whole set rather than
//! one transition. Reported for every audit; gated on fixture sets once variety is planned
//! (TX-03), so here every gate is reported, not asserted.

use serde::{Deserialize, Serialize};

use dj_core::transition::TemplateKind;

/// A technique's family: its template name for now (`plan.md` section 4).
pub fn family(t: TemplateKind) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{t:?}"))
}

/// Thresholds of the set scorecard.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SetGates {
    /// The set gates apply to sets of at least this many transitions.
    pub min_transitions: usize,
    /// V1: the most used family's share, at most.
    pub spread_max: f32,
    /// V3: distinct families in any `range_window` transitions running, at least (without
    /// stems).
    pub range_min: usize,
    /// V3: distinct families with stems ready, at least.
    pub range_min_with_stems: usize,
    /// V3: the window, transitions.
    pub range_window: usize,
    /// V6: body level difference between neighbouring songs, at most, LU.
    pub level_step_lu: f32,
    /// V7: with stems ready, the share of transitions using a stem technique, at least, at a
    /// style of `stems_style_from` or more.
    pub stems_used_min: f32,
    /// V7: the style from which `stems_used_min` applies.
    pub stems_style_from: f64,
}

impl Default for SetGates {
    fn default() -> Self {
        Self {
            min_transitions: 12,
            spread_max: 0.40,
            range_min: 5,
            range_min_with_stems: 7,
            range_window: 20,
            level_step_lu: 3.0,
            stems_used_min: 0.40,
            stems_style_from: 0.5,
        }
    }
}

/// Families that count as half a moment in V4 (TX-08, as the planner's budget counts them).
const HALF_MOMENTS: [&str; 2] = ["tease_recall", "loop_in"];

/// V4's band at a style value: the share of transitions that declare a moment, lowest and
/// highest (`plan.md` section 4).
pub fn moments_band(style: f64) -> (f32, f32) {
    if style < 0.25 {
        (0.0, 1.0 / 8.0)
    } else if style < 0.75 {
        (1.0 / 6.0, 1.0 / 3.0)
    } else {
        (1.0 / 4.0, 1.0 / 2.0)
    }
}

/// V5's band at a style value (TX-10, ADR 0036): the median share of a song that is played,
/// lowest and highest. A regular set lets songs play out, a funky one moves on: the bands fall
/// as the style rises.
pub fn song_length_band(style: f64) -> (f32, f32) {
    if style < 0.25 {
        (0.60, 1.0)
    } else if style < 0.75 {
        (0.45, 0.75)
    } else {
        (0.0, 0.60)
    }
}

/// V5: the median share of a song that is played (TX-10), over every song that both arrives
/// and leaves by a transition in `specs` (the set's transitions in order): from where it is at
/// its arrival's pivot (`incoming_s`) to where it is at its departure's (`outgoing_s`), over
/// its audible span (`spans`, seconds of the song). `None` with fewer than two transitions.
pub fn song_length(
    specs: &[dj_core::transition::TransitionSpec],
    spans: &dyn Fn(dj_core::ids::TrackId) -> Option<(f64, f64)>,
) -> Option<f32> {
    let mut shares: Vec<f64> = specs
        .windows(2)
        .filter(|w| w[0].incoming == w[1].outgoing)
        .filter_map(|w| {
            let (start, end) = spans(w[1].outgoing)?;
            let span = end - start;
            (span > 1e-6).then(|| ((w[1].outgoing_s - w[0].incoming_s) / span).clamp(0.0, 1.0))
        })
        .collect();
    if shares.is_empty() {
        return None;
    }
    shares.sort_by(f64::total_cmp);
    let n = shares.len();
    let median = if n % 2 == 1 {
        shares[n / 2]
    } else {
        0.5 * (shares[n / 2 - 1] + shares[n / 2])
    };
    Some(median as f32)
}

/// Adds V5 to `card` (TX-10): the median share played, and a failure when the set is judged
/// and planned with a style whose band it misses.
pub fn judge_song_length(card: &mut SetScorecard, share: Option<f32>, style: Option<f64>) {
    card.song_length = share;
    if let (true, Some(share), Some(style)) = (card.judged, share, style) {
        let (lo, hi) = song_length_band(style);
        if share < lo - 1e-6 || share > hi + 1e-6 {
            card.failures.push(format!(
                "song length: {:.0} % played (band {:.0} to {:.0} % at style {style:.2})",
                share * 100.0,
                lo * 100.0,
                hi * 100.0
            ));
        }
    }
}

/// One transition as the set scorecard sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct SetEntry {
    /// Its family.
    pub family: String,
    /// Its variant: family, length and parameters.
    pub variant: String,
    /// The technique declares a moment (a drop, a cut, a reset).
    pub moment: bool,
    /// A stem technique, played with both songs' stems (V7, TX-06).
    pub stems: bool,
    /// The link that helped choose its incoming song (TX-11), if any.
    pub link: Option<dj_core::transition::LinkKind>,
}

/// The set scorecard.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetScorecard {
    /// Transitions in the set.
    pub transitions: usize,
    /// The set is long enough for the gates to apply (`SetGates::min_transitions`).
    pub judged: bool,
    /// V1: the most used family and its share of the transitions.
    pub spread: Option<(String, f32)>,
    /// V2: places where one family plays three times in a row.
    pub family_runs: usize,
    /// V2: places where the same variant plays twice in a row.
    pub variant_repeats: usize,
    /// V3: the fewest distinct families in any `range_window` transitions in a row (all of
    /// them when the set is shorter).
    pub range: usize,
    /// V4: transitions that declare a moment, and the share of moments (a tease and recall or
    /// a loop-in counting half, TX-08).
    pub moments: (usize, f32),
    /// V5: median share of a song that is played (TX-10, [`song_length`]).
    pub song_length: Option<f32>,
    /// V6: the largest body level difference between neighbouring songs, LU, and how many
    /// neighbours differ by more than the gate.
    pub level_steps: (f32, usize),
    /// V7: share of transitions using a stem technique (TX-06), when stems were ready.
    pub stems_used: Option<f32>,
    /// V8: the wow inventory, counts by move (TX-07: mashup passages; TX-08: tease and
    /// recall; TX-09: drop swap, double drop, roll into a drop and echo hold into a drop, the
    /// plan's "roll or freeze"; TX-11: links by kind, `link_title_word` the plan's "link by
    /// word" and `link_lift` its "key lift").
    pub wow: Option<Vec<(String, usize)>>,
    /// Set gates not met, in words (reported, not asserted, until TX-03).
    pub failures: Vec<String>,
}

/// Scores a set: `entries` in play order, `body_lufs` each song's body level (after
/// normalisation) in play order, `style` when the set was planned with one, `stems` when
/// stems were ready.
pub fn score_set(
    entries: &[SetEntry],
    body_lufs: &[f32],
    style: Option<f64>,
    stems: bool,
    gates: &SetGates,
) -> SetScorecard {
    let n = entries.len();
    let mut counts: Vec<(String, usize)> = Vec::new();
    for e in entries {
        match counts.iter_mut().find(|(f, _)| *f == e.family) {
            Some((_, c)) => *c += 1,
            None => counts.push((e.family.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let spread = counts
        .first()
        .map(|(f, c)| (f.clone(), *c as f32 / n.max(1) as f32));
    let family_runs = entries
        .windows(3)
        .filter(|w| w[0].family == w[1].family && w[1].family == w[2].family)
        .count();
    let variant_repeats = entries
        .windows(2)
        .filter(|w| w[0].variant == w[1].variant)
        .count();
    let window = gates.range_window.max(1).min(n.max(1));
    let range = if n == 0 {
        0
    } else {
        entries
            .windows(window)
            .map(|w| {
                let mut f: Vec<&str> = w.iter().map(|e| e.family.as_str()).collect();
                f.sort_unstable();
                f.dedup();
                f.len()
            })
            .min()
            .unwrap_or(0)
    };
    let moment_count = entries.iter().filter(|e| e.moment).count();
    // A tease and recall and a loop-in count as half a moment against the budget (TX-08).
    let halves = entries
        .iter()
        .filter(|e| !e.moment && HALF_MOMENTS.contains(&e.family.as_str()))
        .count();
    let moments = (
        moment_count,
        (moment_count as f32 + 0.5 * halves as f32) / n.max(1) as f32,
    );
    let steps: Vec<f32> = body_lufs.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    let level_steps = (
        steps.iter().copied().fold(0.0f32, f32::max),
        steps.iter().filter(|s| **s > gates.level_step_lu).count(),
    );

    let stems_used =
        stems.then(|| entries.iter().filter(|e| e.stems).count() as f32 / n.max(1) as f32);

    let judged = n >= gates.min_transitions;
    let mut failures = Vec::new();
    if judged {
        if let Some((f, share)) = &spread
            && *share > gates.spread_max
        {
            failures.push(format!(
                "spread: {f} {:.0} % (gate {:.0} %)",
                share * 100.0,
                gates.spread_max * 100.0
            ));
        }
        if family_runs > 0 {
            failures.push(format!(
                "runs: one family three times in a row {family_runs}×"
            ));
        }
        if variant_repeats > 0 {
            failures.push(format!(
                "runs: the same variant twice in a row {variant_repeats}×"
            ));
        }
        let range_min = if stems {
            gates.range_min_with_stems
        } else {
            gates.range_min
        };
        if range < range_min {
            failures.push(format!("range: {range} families (gate {range_min})"));
        }
        if let Some(style) = style {
            let (lo, hi) = moments_band(style);
            if moments.1 < lo - 1e-6 || moments.1 > hi + 1e-6 {
                failures.push(format!(
                    "moments: {:.0} % (band {:.0} to {:.0} % at style {style:.2})",
                    moments.1 * 100.0,
                    lo * 100.0,
                    hi * 100.0
                ));
            }
        }
        if let (Some(share), Some(style)) = (stems_used, style)
            && style >= gates.stems_style_from - 1e-9
            && share < gates.stems_used_min - 1e-6
        {
            failures.push(format!(
                "stems used: {:.0} % (gate {:.0} % at style {style:.2})",
                share * 100.0,
                gates.stems_used_min * 100.0
            ));
        }
        if level_steps.1 > 0 {
            failures.push(format!(
                "level steps: {} over {:.1} LU, largest {:.1} LU",
                level_steps.1, gates.level_step_lu, level_steps.0
            ));
        }
    }
    SetScorecard {
        transitions: n,
        judged,
        spread,
        family_runs,
        variant_repeats,
        range,
        moments,
        song_length: None,
        level_steps,
        stems_used,
        wow: Some(
            [
                "mashup_passage",
                "tease_recall",
                "drop_swap",
                "double_drop",
                "roll_drop",
                "echo_hold",
            ]
            .into_iter()
            .map(|f| {
                (
                    f.to_owned(),
                    entries.iter().filter(|e| e.family == f).count(),
                )
            })
            .chain(dj_core::transition::LinkKind::ALL.into_iter().map(|k| {
                (
                    format!("link_{}", k.name()),
                    entries.iter().filter(|e| e.link == Some(k)).count(),
                )
            }))
            .collect(),
        ),
        failures,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn entry(family: &str, len: u32) -> SetEntry {
        SetEntry {
            family: family.into(),
            variant: format!("{family}/{len}"),
            moment: family == "cut_on_one",
            stems: false,
            link: None,
        }
    }

    #[test]
    fn a_samey_set_fails_spread_runs_and_range() {
        // 12 transitions: 7 echo-outs (58 %), three in a row twice, 3 families.
        let fams = [
            ("echo_out", 16),
            ("echo_out", 16),
            ("echo_out", 16),
            ("cut_on_one", 0),
            ("echo_out", 8),
            ("blend_bass_swap", 32),
            ("echo_out", 16),
            ("echo_out", 8),
            ("echo_out", 16),
            ("cut_on_one", 0),
            ("blend_bass_swap", 32),
            ("cut_on_one", 0),
        ];
        let entries: Vec<SetEntry> = fams.iter().map(|(f, l)| entry(f, *l)).collect();
        let body = vec![-14.0; 13];
        let s = score_set(&entries, &body, None, false, &SetGates::default());
        assert!(s.judged);
        let (f, share) = s.spread.clone().unwrap();
        assert_eq!(f, "echo_out");
        assert!((share - 7.0 / 12.0).abs() < 1e-6);
        // Runs of three: positions 0-2, and 6-8.
        assert_eq!(s.family_runs, 2);
        // The same variant twice in a row: echo_out/16 at 0-1 and 1-2.
        assert_eq!(s.variant_repeats, 2);
        assert_eq!(s.range, 3);
        // Three cuts of twelve: 25 %.
        assert_eq!(s.moments.0, 3);
        assert!((s.moments.1 - 0.25).abs() < 1e-6);
        assert_eq!(s.failures.len(), 4, "{:?}", s.failures);
    }

    #[test]
    fn level_steps_are_neighbour_differences() {
        let entries: Vec<SetEntry> = (0..3).map(|_| entry("echo_out", 16)).collect();
        let s = score_set(
            &entries,
            &[-14.0, -18.5, -17.0, -10.0],
            None,
            false,
            &SetGates::default(),
        );
        assert!((s.level_steps.0 - 7.0).abs() < 1e-6);
        assert_eq!(s.level_steps.1, 2);
        // Three transitions: too short to judge.
        assert!(!s.judged && s.failures.is_empty());
    }

    #[test]
    fn range_is_the_poorest_window() {
        let mut entries: Vec<SetEntry> = Vec::new();
        for f in ["a", "b", "c", "d", "e"] {
            entries.push(entry(f, 1));
        }
        for _ in 0..20 {
            entries.push(entry("a", 1));
            entries.push(entry("b", 2));
        }
        let s = score_set(&entries, &[], None, false, &SetGates::default());
        assert_eq!(s.range, 2);
    }

    #[test]
    fn song_length_is_the_median_share_between_pivots_and_judged_by_style() {
        use dj_core::ids::TrackId;
        use dj_core::transition::TransitionSpec;
        let id = |n: u8| TrackId(dj_core::ids::Digest::of_bytes(&[n]));
        // Songs 1 and 2 play from 20 s to 120 s and from 10 s to 70 s of 200 s spans.
        let step = |a: u8, b: u8, out_s: f64, in_s: f64| TransitionSpec {
            template: TemplateKind::EchoOut,
            express: false,
            outgoing: id(a),
            incoming: id(b),
            outgoing_bar: None,
            outgoing_s: out_s,
            incoming_bar: None,
            incoming_s: in_s,
            length_beats: 16,
            length_s: 8.0,
            tempo: dj_core::transition::TempoPlan::Native,
            pitch_shift_semitones: 0,
            params: Default::default(),
            link: None,
        };
        let specs = [
            step(0, 1, 150.0, 20.0),
            step(1, 2, 120.0, 10.0),
            step(2, 3, 70.0, 0.0),
        ];
        let spans = |_: TrackId| Some((0.0, 200.0));
        let share = song_length(&specs, &spans).unwrap();
        assert!((share - 0.4).abs() < 1e-6, "{share}");
        let entries: Vec<SetEntry> = (0..12).map(|i| entry("x", i)).collect();
        let mut card = score_set(&entries, &[], Some(0.0), false, &SetGates::default());
        judge_song_length(&mut card, Some(share), Some(0.0));
        assert!(card.failures.iter().any(|f| f.starts_with("song length")));
        let mut card = score_set(&entries, &[], Some(1.0), false, &SetGates::default());
        judge_song_length(&mut card, Some(share), Some(1.0));
        assert!(!card.failures.iter().any(|f| f.starts_with("song length")));
        assert_eq!(card.song_length, Some(share));
    }

    #[test]
    fn moments_are_judged_against_the_style_band() {
        let entries: Vec<SetEntry> = (0..12)
            .map(|i| entry(if i % 2 == 0 { "cut_on_one" } else { "x" }, i))
            .collect();
        let s = score_set(&entries, &[], Some(0.0), false, &SetGates::default());
        assert!(s.failures.iter().any(|f| f.starts_with("moments")));
        let s = score_set(&entries, &[], Some(1.0), false, &SetGates::default());
        assert!(!s.failures.iter().any(|f| f.starts_with("moments")));
    }
}

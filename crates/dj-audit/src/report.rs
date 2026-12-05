//! Writing an audit: `audit.json` (every number) and `report.html` (curves, scorecards and
//! audio clips, worst transition first), plus an aggregate summary with no names in it.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::meter::{Curves, FLOOR_DB};
use crate::run::{Audit, AuditError, AuditTransition};
use crate::set::SetScorecard;

/// Aggregate numbers of an audit: safe to record in the repository (no names).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    /// Transitions audited.
    pub transitions: usize,
    /// Transitions meeting every gate.
    pub passing: usize,
    /// Median score.
    pub median_score: f32,
    /// Median and worst hole, LU.
    pub hole_lu: (f32, f32),
    /// Median and worst jump, dB.
    pub jump_db: (f32, f32),
    /// Median and worst exit level below body, LU.
    pub exit_lu: (f32, f32),
    /// Median and worst entry level below body, LU.
    pub entry_lu: (f32, f32),
    /// Median and worst bass clash, beats.
    pub bass_clash_beats: (f32, f32),
    /// Transitions failing each gate, by gate name.
    pub failing: Vec<(String, usize)>,
    /// Transitions per technique.
    pub techniques: Vec<(String, usize)>,
    /// S15: the 90th percentile of the planner's prediction error for the hole (LU) and the
    /// jump (dB), over transitions with a prediction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prediction_p90: Option<(f32, f32)>,
    /// S15 for the bass clash (TX-01): the 90th percentile of the prediction error, beats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prediction_bass_p90: Option<f32>,
    /// How well the library is analysed for mixing, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<crate::library::AnalysisSummary>,
    /// The set scorecard over the audited sets (M10), when sets were scored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets: Option<SetsSummary>,
    /// Why other families lost, counted over every transition: (family, cause, count).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub causes: Vec<(String, String, usize)>,
    /// Audition (TX-04), when the transitions were settled by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audition: Option<AuditionSummary>,
    /// Exits that follow a hook (TX-05): (following one, with the outgoing song's hook known).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exits_after_hook: Option<(usize, usize)>,
    /// The mashup map the sets were planned with (TX-07), when any song had stems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mashup_map: Option<MashupMapSummary>,
}

/// The mashup map over the audited folder (TX-07), as aggregates.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MashupMapSummary {
    /// Songs with a stems layer the map could read.
    pub songs: usize,
    /// Entries of the map (ordered pair and role) scoring `planner.mashup.min_score` or more.
    pub entries: usize,
    /// Songs with at least one partner (an entry kept for them scoring
    /// `planner.mashup.partner_score` or more).
    pub songs_with_partner: usize,
}

/// What audition did over a set of transitions (TX-04).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AuditionSummary {
    /// Transitions rendered and measured before they played.
    pub auditioned: usize,
    /// Transitions planned from the prediction alone.
    pub predicted: usize,
    /// Auditioned transitions whose candidate was a repair.
    pub repaired: usize,
    /// Auditioned transitions where the planner's first pick failed a gate and another
    /// candidate (or a repair) played.
    pub rejected: usize,
    /// Auditioned transitions where no candidate met every gate.
    pub none_passed: usize,
    /// Renders made.
    pub renders: usize,
    /// S15 against the audition: the 90th percentile of |predicted − auditioned| for the hole
    /// (LU) and the jump (dB).
    pub prediction_p90: Option<(f32, f32)>,
    /// How well the audition agrees with the whole-set audit: the 90th percentile of
    /// |auditioned − audited| for the hole (LU) and the jump (dB).
    pub agreement_p90: Option<(f32, f32)>,
}

/// The audition summary of `t`, when any was settled by audition.
fn summarize_auditions(t: &[AuditTransition]) -> Option<AuditionSummary> {
    let notes: Vec<(&AuditTransition, &crate::audition::AuditionNote)> = t
        .iter()
        .filter_map(|x| x.audition.as_ref().map(|n| (x, n)))
        .collect();
    if notes.is_empty() {
        return None;
    }
    let mut s = AuditionSummary::default();
    let (mut ph, mut pj, mut ah, mut aj) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (tr, n) in notes {
        s.renders += n.renders as usize;
        if n.mode == crate::audition::Mode::Predicted {
            s.predicted += 1;
            continue;
        }
        s.auditioned += 1;
        if !n.repairs.is_empty() {
            s.repaired += 1;
        }
        if n.chosen.is_some_and(|c| c > 0) {
            s.rejected += 1;
        }
        let Some(c) = n.chosen.and_then(|c| n.candidates.get(c)) else {
            continue;
        };
        if !c.failures.is_empty() {
            s.none_passed += 1;
        }
        if let (Some(h), Some(j)) = (c.hole_lu, c.jump_db) {
            let sc = &tr.scorecard;
            if let (Some(p), Some(q)) = (sc.predicted_hole_lu, sc.predicted_jump_db) {
                ph.push((p.max(0.0) - h.max(0.0)).abs());
                pj.push((q - j).abs());
            }
            ah.push((h.max(0.0) - sc.hole_lu.max(0.0)).abs());
            aj.push((j - sc.jump_db).abs());
        }
    }
    let p90 = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v.get(((v.len().max(1) - 1) as f64 * 0.9).round() as usize)
            .copied()
    };
    s.prediction_p90 = p90(ph).zip(p90(pj));
    s.agreement_p90 = p90(ah).zip(p90(aj));
    Some(s)
}

/// The set scorecard over several sets: each V at its worst, and how many sets meet the gates.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SetsSummary {
    /// Sets scored.
    pub sets: usize,
    /// Sets long enough to judge.
    pub judged: usize,
    /// Judged sets meeting every set gate.
    pub passing: usize,
    /// V1: the largest share of one family in a set.
    pub spread_worst: f32,
    /// V2: places with one family three times in a row, over all sets.
    pub family_runs: usize,
    /// V2: places with the same variant twice in a row, over all sets.
    pub variant_repeats: usize,
    /// V3: the poorest set's range.
    pub range_min: usize,
    /// V4: share of all transitions that declare a moment.
    pub moments_share: f32,
    /// V5: the lowest and highest set's median share of a song played (TX-10).
    #[serde(default)]
    pub song_length: Option<[f32; 2]>,
    /// V6: the largest level step between neighbours in any set, LU.
    pub level_step_worst_lu: f32,
    /// V6: neighbours over the gate, over all sets.
    pub level_steps_over: usize,
    /// V7: share of all transitions using a stem technique, over the sets with stems ready
    /// (`None` when none had them).
    #[serde(default)]
    pub stems_used: Option<f32>,
    /// V8: mashup passages over all sets (TX-07).
    #[serde(default)]
    pub mashup_passages: usize,
    /// V8: links over all sets, by kind (TX-11: `title_word`, `double`, `era`, `lift`,
    /// `contrast`, in that order).
    #[serde(default)]
    pub links: Vec<(String, usize)>,
    /// Set gates failed, by name, counted over sets.
    pub failing: Vec<(String, usize)>,
}

/// V8's count of mashup passages in a set.
fn mashups(s: &SetScorecard) -> usize {
    wow(s, "mashup_passage")
}

/// V8's count of `name` in a set.
fn wow(s: &SetScorecard, name: &str) -> usize {
    s.wow
        .as_ref()
        .and_then(|w| w.iter().find(|(m, _)| m == name))
        .map_or(0, |(_, c)| *c)
}

/// V8's links in a set by kind (TX-11), in `LinkKind::ALL`'s order.
fn links(s: &SetScorecard) -> Vec<(String, usize)> {
    dj_core::transition::LinkKind::ALL
        .into_iter()
        .map(|k| (k.name().to_owned(), wow(s, &format!("link_{}", k.name()))))
        .collect()
}

/// Links by kind in words: "title_word 2, double 0, …".
fn links_text(l: &[(String, usize)]) -> String {
    l.iter()
        .map(|(k, n)| format!("{k} {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Aggregates set scorecards.
pub fn summarize_sets(sets: &[SetScorecard]) -> Option<SetsSummary> {
    if sets.is_empty() {
        return None;
    }
    let total: usize = sets.iter().map(|s| s.transitions).sum();
    let mut failing: Vec<(String, usize)> = Vec::new();
    for s in sets {
        let mut names: Vec<String> = s
            .failures
            .iter()
            .map(|f| f.split(':').next().unwrap_or(f).trim().to_owned())
            .collect();
        names.sort();
        names.dedup();
        for n in names {
            match failing.iter_mut().find(|(x, _)| *x == n) {
                Some((_, c)) => *c += 1,
                None => failing.push((n, 1)),
            }
        }
    }
    failing.sort();
    Some(SetsSummary {
        sets: sets.len(),
        judged: sets.iter().filter(|s| s.judged).count(),
        passing: sets
            .iter()
            .filter(|s| s.judged && s.failures.is_empty())
            .count(),
        spread_worst: sets
            .iter()
            .filter_map(|s| s.spread.as_ref().map(|x| x.1))
            .fold(0.0, f32::max),
        family_runs: sets.iter().map(|s| s.family_runs).sum(),
        variant_repeats: sets.iter().map(|s| s.variant_repeats).sum(),
        range_min: sets.iter().map(|s| s.range).min().unwrap_or(0),
        moments_share: sets.iter().map(|s| s.moments.0).sum::<usize>() as f32 / total.max(1) as f32,
        song_length: sets
            .iter()
            .filter_map(|s| s.song_length)
            .fold(None, |acc: Option<[f32; 2]>, x| {
                Some(acc.map_or([x, x], |[lo, hi]| [lo.min(x), hi.max(x)]))
            }),
        level_step_worst_lu: sets.iter().map(|s| s.level_steps.0).fold(0.0, f32::max),
        level_steps_over: sets.iter().map(|s| s.level_steps.1).sum(),
        stems_used: {
            let with: Vec<&SetScorecard> = sets.iter().filter(|s| s.stems_used.is_some()).collect();
            let n: usize = with.iter().map(|s| s.transitions).sum();
            let used: f32 = with
                .iter()
                .map(|s| s.stems_used.unwrap_or(0.0) * s.transitions as f32)
                .sum();
            (!with.is_empty()).then(|| used / n.max(1) as f32)
        },
        mashup_passages: sets.iter().map(mashups).sum(),
        links: dj_core::transition::LinkKind::ALL
            .into_iter()
            .map(|k| {
                let name = k.name();
                (
                    name.to_owned(),
                    sets.iter().map(|s| wow(s, &format!("link_{name}"))).sum(),
                )
            })
            .collect(),
        failing,
    })
}

/// Counts why other families lost, over transitions: (family, cause, count), most first.
pub fn count_causes(t: &[AuditTransition]) -> Vec<(String, String, usize)> {
    let mut out: Vec<(String, String, usize)> = Vec::new();
    for tr in t {
        for a in &tr.alternatives {
            let cause = a.cause.words().to_owned();
            match out
                .iter_mut()
                .find(|(f, c, _)| *f == a.family && *c == cause)
            {
                Some((_, _, n)) => *n += 1,
                None => out.push((a.family.clone(), cause, 1)),
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0).then(b.2.cmp(&a.2)).then(a.1.cmp(&b.1)));
    out
}

fn median_worst(mut v: Vec<f32>) -> (f32, f32) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    v.sort_by(f32::total_cmp);
    (v[v.len() / 2], v[v.len() - 1])
}

fn template_name(t: &AuditTransition) -> String {
    serde_json::to_value(t.template)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("{:?}", t.template))
}

/// Aggregates an audit.
pub fn summarize(a: &Audit) -> Summary {
    let mut s = summarize_transitions(&a.transitions);
    s.sets = summarize_sets(std::slice::from_ref(&a.set));
    s
}

/// Aggregates transitions from one or several audits.
pub fn summarize_transitions(t: &[AuditTransition]) -> Summary {
    let col = |f: &dyn Fn(&AuditTransition) -> f32| t.iter().map(f).collect::<Vec<_>>();
    let mut failing: Vec<(String, usize)> = Vec::new();
    for tr in t {
        // Each gate counts once per transition (beat offset has two parts).
        let mut gates: Vec<String> = tr
            .scorecard
            .failures
            .iter()
            .map(|f| {
                f.split(|c: char| c.is_ascii_digit() || c == '(')
                    .next()
                    .unwrap_or(f)
                    .trim()
                    .to_owned()
            })
            .collect();
        gates.sort();
        gates.dedup();
        for name in gates {
            match failing.iter_mut().find(|(n, _)| *n == name) {
                Some((_, c)) => *c += 1,
                None => failing.push((name, 1)),
            }
        }
    }
    failing.sort();
    let mut techniques: Vec<(String, usize)> = Vec::new();
    for tr in t {
        let name = template_name(tr);
        match techniques.iter_mut().find(|(n, _)| *n == name) {
            Some((_, c)) => *c += 1,
            None => techniques.push((name, 1)),
        }
    }
    techniques.sort();
    Summary {
        transitions: t.len(),
        passing: t.iter().filter(|x| x.scorecard.failures.is_empty()).count(),
        median_score: median_worst(col(&|x| x.scorecard.score)).0,
        hole_lu: median_worst(col(&|x| x.scorecard.hole_lu)),
        jump_db: median_worst(col(&|x| x.scorecard.jump_db)),
        exit_lu: median_worst(col(&|x| x.scorecard.exit_lu)),
        entry_lu: median_worst(col(&|x| x.scorecard.entry_lu)),
        bass_clash_beats: median_worst(col(&|x| x.scorecard.bass_clash_beats)),
        failing,
        techniques,
        prediction_p90: prediction_p90(t),
        prediction_bass_p90: prediction_bass_p90(t),
        analysis: None,
        sets: None,
        causes: count_causes(t),
        audition: summarize_auditions(t),
        exits_after_hook: {
            let known: Vec<bool> = t.iter().filter_map(|x| x.after_hook).collect();
            (!known.is_empty()).then(|| (known.iter().filter(|&&b| b).count(), known.len()))
        },
        mashup_map: None,
    }
}

/// S15: the 90th percentile of |predicted - measured| for the hole and the jump.
fn prediction_p90(t: &[AuditTransition]) -> Option<(f32, f32)> {
    let mut holes = Vec::new();
    let mut jumps = Vec::new();
    for tr in t {
        let s = &tr.scorecard;
        if let (Some(h), Some(j)) = (s.predicted_hole_lu, s.predicted_jump_db) {
            // Negative holes (the mix above both bodies) are no hole: compare from zero.
            holes.push((h.max(0.0) - s.hole_lu.max(0.0)).abs());
            jumps.push((j - s.jump_db).abs());
        }
    }
    if holes.is_empty() {
        return None;
    }
    let p90 = |mut v: Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[((v.len() - 1) as f64 * 0.9).round() as usize]
    };
    Some((p90(holes), p90(jumps)))
}

fn prediction_bass_p90(t: &[AuditTransition]) -> Option<f32> {
    let mut e: Vec<f32> = t
        .iter()
        .filter_map(|tr| {
            let s = &tr.scorecard;
            s.predicted_bass_clash_beats
                .map(|p| (p - s.bass_clash_beats).abs())
        })
        .collect();
    if e.is_empty() {
        return None;
    }
    e.sort_by(f32::total_cmp);
    Some(e[((e.len() - 1) as f64 * 0.9).round() as usize])
}

/// The summary as a few lines of text.
pub fn summary_text(s: &Summary) -> String {
    let mut o = String::new();
    let _ = writeln!(
        o,
        "{} transitions, {} meet every gate; median score {:.0}",
        s.transitions, s.passing, s.median_score
    );
    let _ = writeln!(
        o,
        "  hole {:.1} LU median / {:.1} worst; jump {:.1} dB / {:.1}; exit below body {:.1} LU / {:.1}; entry below body {:.1} LU / {:.1}; bass clash {:.1} beats / {:.1}",
        s.hole_lu.0,
        s.hole_lu.1,
        s.jump_db.0,
        s.jump_db.1,
        s.exit_lu.0,
        s.exit_lu.1,
        s.entry_lu.0,
        s.entry_lu.1,
        s.bass_clash_beats.0,
        s.bass_clash_beats.1
    );
    let failing: Vec<String> = s.failing.iter().map(|(n, c)| format!("{n}: {c}")).collect();
    let _ = writeln!(
        o,
        "  failing gates: {}",
        if failing.is_empty() {
            "none".into()
        } else {
            failing.join(", ")
        }
    );
    let techniques: Vec<String> = s
        .techniques
        .iter()
        .map(|(n, c)| format!("{n} {c}"))
        .collect();
    let _ = writeln!(o, "  techniques: {}", techniques.join(", "));
    if let Some((h, j)) = s.prediction_p90 {
        let _ = writeln!(
            o,
            "  prediction error (S15, p90): hole {h:.1} LU, jump {j:.1} dB"
        );
    }
    if let Some(b) = s.prediction_bass_p90 {
        let _ = writeln!(o, "  prediction error (S15, p90): bass clash {b:.2} beats");
    }
    if let Some(a) = &s.audition {
        let pair = |p: Option<(f32, f32)>| {
            p.map_or_else(
                || "—".to_owned(),
                |(h, j)| format!("hole {h:.1} LU, jump {j:.1} dB"),
            )
        };
        let _ = writeln!(
            o,
            "  audition: {} auditioned, {} predicted, {} rejected the first pick, {} repaired, {} with no passing candidate, {} renders; prediction against audition (p90): {}; audition against the audit (p90): {}",
            a.auditioned,
            a.predicted,
            a.rejected,
            a.repaired,
            a.none_passed,
            a.renders,
            pair(a.prediction_p90),
            pair(a.agreement_p90)
        );
    }
    if let Some(m) = &s.mashup_map {
        let _ = writeln!(
            o,
            "  mashup map: {} songs with stems, {} entries, {} songs with a partner",
            m.songs, m.entries, m.songs_with_partner
        );
    }
    if let Some((after, known)) = s.exits_after_hook {
        let _ = writeln!(
            o,
            "  exits after a hook: {after} of {known} with the outgoing song's hook known"
        );
    }
    if let Some(v) = &s.sets {
        let _ = writeln!(
            o,
            "  set scorecard ({} sets, {} long enough to judge, {} meet every set gate): V1 spread {:.0} % worst; V2 family runs {}, variant repeats {}; V3 range {} at poorest; V4 moments {:.0} %; V5 {}; V6 level steps over 3 LU {} (largest {:.1} LU); V7 {}; V8 mashup passages {}, links {}",
            v.sets,
            v.judged,
            v.passing,
            v.spread_worst * 100.0,
            v.family_runs,
            v.variant_repeats,
            v.range_min,
            v.moments_share * 100.0,
            v.song_length.map_or_else(
                || "n/a".to_owned(),
                |[lo, hi]| format!("song played {:.0} to {:.0} %", lo * 100.0, hi * 100.0)
            ),
            v.level_steps_over,
            v.level_step_worst_lu,
            v.stems_used.map_or_else(
                || "n/a (no stems)".to_owned(),
                |x| format!("stems used {:.0} %", x * 100.0)
            ),
            v.mashup_passages,
            links_text(&v.links)
        );
        if !v.failing.is_empty() {
            let f: Vec<String> = v.failing.iter().map(|(n, c)| format!("{n}: {c}")).collect();
            let _ = writeln!(o, "  failing set gates (sets): {}", f.join(", "));
        }
    }
    if !s.causes.is_empty() {
        let _ = writeln!(o, "  why other families lost (family: cause count):");
        let mut family = "";
        let mut line = String::new();
        for (f, c, n) in &s.causes {
            if f != family {
                if !line.is_empty() {
                    let _ = writeln!(o, "{line}");
                }
                family = f;
                line = format!("    {f}:");
            }
            let _ = write!(line, " {c} {n};");
        }
        if !line.is_empty() {
            let _ = writeln!(o, "{line}");
        }
    }
    if let Some(a) = &s.analysis {
        o.push_str(&crate::library::analysis_text(a));
    }
    o
}

/// The set scorecard as an HTML block.
fn set_html(s: &SetScorecard) -> String {
    let na = "<span class=\"muted\">not applicable yet</span>";
    let mut o = String::from("<h2>The set</h2>");
    if !s.judged {
        o.push_str("<p class=\"muted\">Fewer than 12 transitions: reported, not judged.</p>");
    } else if s.failures.is_empty() {
        o.push_str("<p class=\"ok\">Meets every set gate.</p>");
    } else {
        let _ = write!(o, "<p class=\"bad\">{}</p>", escape(&s.failures.join("; ")));
    }
    let spread = s.spread.as_ref().map_or_else(
        || "n/a".to_owned(),
        |(f, x)| format!("{} {:.0} %", escape(f), x * 100.0),
    );
    let _ = write!(
        o,
        "<table><tr><td>V1 spread</td><td>{spread}</td><td>V2 runs</td><td>{} family, {} variant</td></tr>\
         <tr><td>V3 range</td><td>{} families</td><td>V4 moments</td><td>{} ({:.0} %)</td></tr>\
         <tr><td>V5 song length</td><td>{}</td><td>V6 level steps</td><td>{} over 3 LU, largest {:.1} LU</td></tr>\
         <tr><td>V7 stems used</td><td>{}</td><td>V8 wow inventory</td><td>{} mashup passages; links: {}</td></tr></table>",
        s.family_runs,
        s.variant_repeats,
        s.range,
        s.moments.0,
        s.moments.1 * 100.0,
        s.song_length
            .map_or_else(|| na.to_owned(), |x| format!("{:.0} % played", x * 100.0)),
        s.level_steps.1,
        s.level_steps.0,
        s.stems_used.map_or_else(
            || "<span class=\"muted\">no stems</span>".to_owned(),
            |x| format!("{:.0} %", x * 100.0)
        ),
        mashups(s),
        escape(&links_text(&links(s)))
    );
    o
}

/// Escapes text for HTML.
pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// An SVG polyline of `values` (curve `c`) between output times `from..to`.
fn polyline(
    c: &Curves,
    values: &[f32],
    from: f64,
    to: f64,
    x: &dyn Fn(f64) -> f64,
    y: &dyn Fn(f32) -> f64,
) -> String {
    let mut pts = String::new();
    for i in c.range(from, to) {
        if let Some(v) = values.get(i) {
            let _ = write!(pts, "{:.1},{:.1} ", x(c.time(i)), y(v.max(-60.0)));
        }
    }
    pts
}

fn plot(a: &Audit, t: &AuditTransition) -> String {
    const W: f64 = 900.0;
    const H: f64 = 240.0;
    const PAD: f64 = 36.0;
    let from = (t.start_s - 10.0).max(0.0);
    let to = t.end_s + 10.0;
    let x = |s: f64| PAD + (s - from) / (to - from) * (W - 2.0 * PAD);
    let y = |db: f32| PAD / 2.0 + (f64::from(-db).clamp(0.0, 60.0) / 60.0) * (H - PAD);
    let (ta, tb) = (&a.tracks[t.from], &a.tracks[t.to]);
    let mut svg = format!(
        r#"<svg viewBox="0 0 {W} {H}" role="img" aria-label="Loudness through transition {}">"#,
        t.index + 1
    );
    for db in [0, -10, -20, -30, -40, -50, -60] {
        let yy = y(db as f32);
        let _ = write!(
            svg,
            r#"<line x1="{PAD}" x2="{}" y1="{yy:.1}" y2="{yy:.1}" class="grid"/><text x="2" y="{:.1}" class="axis">{db}</text>"#,
            W - PAD,
            yy + 4.0
        );
    }
    for (s, label) in [(t.start_s, "start"), (t.pivot_s, "pivot"), (t.end_s, "end")] {
        let xx = x(s);
        let _ = write!(
            svg,
            r#"<line x1="{xx:.1}" x2="{xx:.1}" y1="{:.1}" y2="{:.1}" class="mark"/><text x="{:.1}" y="12" class="axis">{label}</text>"#,
            PAD / 2.0,
            H - PAD / 2.0,
            xx + 3.0
        );
    }
    let body = y(ta.body_lufs.min(tb.body_lufs));
    let _ = write!(
        svg,
        r#"<line x1="{PAD}" x2="{}" y1="{body:.1}" y2="{body:.1}" class="body"/>"#,
        W - PAD
    );
    let lines = [
        (
            polyline(&ta.curves, &ta.curves.bass, from, to, &x, &y),
            "a bass",
        ),
        (
            polyline(&tb.curves, &tb.curves.bass, from, to, &x, &y),
            "b bass",
        ),
        (
            polyline(&ta.curves, &ta.curves.momentary, from, to, &x, &y),
            "a",
        ),
        (
            polyline(&tb.curves, &tb.curves.momentary, from, to, &x, &y),
            "b",
        ),
        (polyline(&a.mix, &a.mix.momentary, from, to, &x, &y), "mix"),
    ];
    for (pts, class) in lines {
        let _ = write!(svg, r#"<polyline points="{pts}" class="{class}"/>"#);
    }
    svg.push_str("</svg>");
    svg
}

fn opt<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "n/a".to_owned(), |x| x.to_string())
}

fn yes_no(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "yes",
        Some(false) => "no",
        None => "n/a",
    }
}

/// Renders `report.html`.
pub fn html(a: &Audit, title: &str) -> String {
    let s = summarize(a);
    let mut o = String::new();
    let _ = write!(
        o,
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{}</title><style>
:root{{color-scheme:light dark;--bg:#fff;--fg:#111;--muted:#666;--line:#ddd;--a:#1f6fd1;--b:#d1661f;--mix:#111;--bad:#b3261e;--ok:#1b7f3b}}
@media (prefers-color-scheme:dark){{:root{{--bg:#111418;--fg:#eef2f7;--muted:#9aa5b1;--line:#2c3440;--mix:#eef2f7;--a:#6cb2ff;--b:#ffad66;--bad:#ff8a80;--ok:#6fdc8c}}}}
body{{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;margin:0 auto;max-width:960px;padding:16px}}
table{{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}}td,th{{border-bottom:1px solid var(--line);padding:4px 6px;text-align:left}}
svg{{width:100%;height:auto;background:transparent}}.grid{{stroke:var(--line)}}.axis{{fill:var(--muted);font-size:10px}}.mark{{stroke:var(--muted);stroke-dasharray:3 3}}
.body{{stroke:var(--ok);stroke-dasharray:6 4}}polyline{{fill:none;stroke-width:1.5}}.mix{{stroke:var(--mix);stroke-width:2}}.a{{stroke:var(--a)}}.b{{stroke:var(--b)}}
.a.bass,.bass{{stroke-dasharray:2 3;stroke-width:1}}.b.bass{{stroke:var(--b)}}.bad{{color:var(--bad)}}.ok{{color:var(--ok)}}section{{border-top:2px solid var(--line);margin-top:24px;padding-top:8px}}
.legend span{{margin-right:12px}}.muted{{color:var(--muted)}}
</style></head><body><h1>{}</h1><p>{} transitions, <strong>{}</strong> meet every gate, median score {:.0}. Worst first.</p>
<p class="legend"><span style="color:var(--mix)">— mix</span><span style="color:var(--a)">— outgoing alone</span><span style="color:var(--b)">— incoming alone</span><span class="muted">dotted: bass band; dashed green: quieter song's body level</span></p>
<table><tr><th>#</th><th>technique</th><th>score</th><th>hole LU</th><th>jump dB</th><th>exit LU</th><th>entry LU</th><th>bass beats</th><th>failures</th></tr>"#,
        escape(title),
        escape(title),
        s.transitions,
        s.passing,
        s.median_score
    );
    let mut order: Vec<&AuditTransition> = a.transitions.iter().collect();
    order.sort_by(|x, y| x.scorecard.score.total_cmp(&y.scorecard.score));
    for t in &order {
        let c = &t.scorecard;
        let _ = write!(
            o,
            r##"<tr><td><a href="#t{}">{}</a></td><td>{}</td><td class="{}">{:.0}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td><td>{}</td></tr>"##,
            t.index + 1,
            t.index + 1,
            escape(&template_name(t)),
            if c.failures.is_empty() { "ok" } else { "bad" },
            c.score,
            c.hole_lu,
            c.jump_db,
            c.exit_lu,
            c.entry_lu,
            c.bass_clash_beats,
            c.failures.len()
        );
    }
    o.push_str("</table>");
    o.push_str(&set_html(&a.set));
    for t in &order {
        let c = &t.scorecard;
        let (ta, tb) = (&a.tracks[t.from], &a.tracks[t.to]);
        let _ = write!(
            o,
            r#"<section id="t{}"><h2>{}. {} → {} <span class="muted">({}, score {:.0})</span></h2>"#,
            t.index + 1,
            t.index + 1,
            escape(&ta.name),
            escape(&tb.name),
            escape(&template_name(t)),
            c.score
        );
        if c.failures.is_empty() {
            o.push_str(r#"<p class="ok">Meets every gate.</p>"#);
        } else {
            let _ = write!(
                o,
                r#"<p class="bad">{}</p>"#,
                escape(&c.failures.join("; "))
            );
        }
        o.push_str(&plot(a, t));
        if let Some(clip) = &t.clip {
            let _ = write!(
                o,
                r#"<p><audio controls preload="none" src="{}"></audio> <span class="muted">from {:.1} s of the set</span></p>"#,
                escape(clip),
                t.clip_start_s
            );
        }
        let _ = write!(
            o,
            "<table><tr><td>S1 hole</td><td>{:.1} LU</td><td>S2 jump</td><td>{:.1} dB</td></tr>\
             <tr><td>S3 exit below body</td><td>{:.1} LU</td><td>S4 entry below body</td><td>{:.1} LU</td></tr>\
             <tr><td>S5 bass clash</td><td>{:.1} beats</td><td>S6 vocal clash</td><td>{}</td></tr>\
             <tr><td>S7 beat offset</td><td>{} / {} ms</td><td>S8 downbeats match</td><td>{}</td></tr>\
             <tr><td>S9 clash on the circle of fifths</td><td>{} s</td><td>S10 on the phrase</td><td>{}</td></tr>\
             <tr><td>S11 vocal cut</td><td>{}</td><td>S12 stretch / pitch</td><td>{:.1} % / {:.1} st</td></tr>\
             <tr><td>S16 impact</td><td>{}</td><td>S17 seams</td><td>{}</td></tr>\
             <tr><td>body levels</td><td>{:.1} / {:.1} LUFS</td><td>start · pivot · end</td><td>{:.1} · {:.1} · {:.1} s</td></tr></table>",
            c.hole_lu,
            c.jump_db,
            c.exit_lu,
            c.entry_lu,
            c.bass_clash_beats,
            opt(c.vocal_clash_bars),
            opt(c.beat_median_ms),
            opt(c.beat_worst_ms),
            yes_no(c.downbeats_match),
            opt(c.key_clash_s.map(|v| format!("{v:.1}"))),
            yes_no(c.on_phrase),
            yes_no(c.vocal_cut),
            c.max_stretch * 100.0,
            c.max_pitch,
            c.impact.map_or_else(
                || "n/a".to_owned(),
                |i| format!(
                    "lands {} ms, first bar {:.1} LU below body, low band back {} beats",
                    opt(i.landing_ms.map(|v| format!("{v:.0}"))),
                    i.first_bar_below_body_lu,
                    opt(i.bass_back_beats.map(|v| format!("{v:.1}")))
                )
            ),
            opt(c.seam_rise_db.map(|v| format!("{v:.1} dB"))),
            ta.body_lufs,
            tb.body_lufs,
            t.start_s,
            t.pivot_s,
            t.end_s
        );
        if !t.alternatives.is_empty() {
            o.push_str(
                "<table><tr><th>other family</th><th>its cheapest option</th><th>lost on</th></tr>",
            );
            for alt in &t.alternatives {
                let _ = write!(
                    o,
                    "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                    escape(&alt.family),
                    alt.cost
                        .map_or_else(|| "not possible".to_owned(), |c| format!("{c:.2}")),
                    escape(alt.cause.words())
                );
            }
            o.push_str("</table>");
        }
        o.push_str("</section>");
    }
    let _ = write!(
        o,
        r#"<p class="muted">Mix peak {:.2} dBFS. Curves below {FLOOR_DB} are silence.</p></body></html>"#,
        a.mix_peak_dbfs
    );
    o
}

/// Writes `audit.json` and `report.html` into `dir`.
///
/// # Errors
///
/// When a file cannot be written.
pub fn write(a: &Audit, dir: &Path, title: &str) -> Result<(), AuditError> {
    let w = |name: &str, body: String| {
        let path = dir.join(name);
        std::fs::write(&path, body).map_err(|e| AuditError::Write {
            path,
            message: e.to_string(),
        })
    };
    let json = serde_json::to_string(a).map_err(|e| AuditError::Write {
        path: dir.join("audit.json"),
        message: e.to_string(),
    })?;
    w("audit.json", json)?;
    w("report.html", html(a, title))
}

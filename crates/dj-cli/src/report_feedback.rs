//! `dj feedback report` (FB-06): what the host's ratings say, as numbers.
//!
//! Approval always comes with a 95 % Wilson interval and its count; builds are compared only
//! with enough ratings. The two lists that drive the work are the blind spots (thumbs down
//! with every gate met: a measurement is missing) and the false alarms (thumbs up with a gate
//! failed: a gate is wrong). `report.html` names songs and stays out of the repository;
//! `summary.json` holds aggregates only.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;
use clap::Args;
use dj_audit::report::escape;
use dj_core::music::{CirclePosition, KeyRelation};
use dj_core::transition::TempoPlan;
use dj_server::Reason;
use dj_server::feedback::FeedbackLine;
use dj_server::record::TransitionRecord;
use serde::Serialize;

use crate::feedback::{Log, is_up, state_dir};
use crate::measure::MeasuredLine;

/// Fewer ratings than this per build: the report does not compare builds.
pub(crate) const MIN_TO_COMPARE: usize = 30;

/// `dj feedback report`.
#[derive(Debug, Args)]
pub(crate) struct ReportArgs {
    /// Where the records are (default: $DJ_HOME).
    #[arg(long)]
    pub(crate) state_dir: Option<PathBuf>,
    /// Where to write `report.html` and `summary.json` (default: target/feedback).
    #[arg(long, default_value = "target/feedback")]
    pub(crate) out: PathBuf,
}

/// The 95 % Wilson score interval of `up` out of `n`, as fractions.
pub(crate) fn wilson(up: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = 1.959_963_984_540_054_f64;
    let (n, p) = (n as f64, up as f64 / n as f64);
    let denom = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / denom;
    let half = z * ((p * (1.0 - p) + z * z / (4.0 * n)) / n).sqrt() / denom;
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

/// Ups, downs and the interval of a group.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Approval {
    pub(crate) up: usize,
    pub(crate) down: usize,
    pub(crate) approval: Option<f64>,
    pub(crate) interval: (f64, f64),
}

impl Approval {
    fn add(&mut self, up: bool) {
        if up {
            self.up += 1;
        } else {
            self.down += 1;
        }
        let n = self.up + self.down;
        self.approval = Some(self.up as f64 / n as f64);
        self.interval = wilson(self.up, n);
    }

    fn n(&self) -> usize {
        self.up + self.down
    }
}

/// How well one measurement separates thumbs down from thumbs up.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct Separation {
    pub(crate) measurement: String,
    pub(crate) mean_up: Option<f64>,
    pub(crate) mean_down: Option<f64>,
    /// Probability that a thumbs-down transition measures worse than a thumbs-up one (0.5:
    /// no separation; 1: perfect).
    pub(crate) auc: Option<f64>,
    pub(crate) n: usize,
}

/// The aggregates (no names): safe to record.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub(crate) struct FeedbackSummary {
    pub(crate) played: usize,
    pub(crate) rated: usize,
    pub(crate) coverage: Option<f64>,
    pub(crate) overall: Approval,
    /// Per build (commit and planner version), oldest first.
    pub(crate) builds: Vec<(String, Approval)>,
    pub(crate) by_technique: Vec<(String, Approval)>,
    pub(crate) by_cause: Vec<(String, Approval)>,
    pub(crate) by_tempo: Vec<(String, Approval)>,
    pub(crate) by_key: Vec<(String, Approval)>,
    /// Reason counts: `(reason, count, of which the measurement it points at passed)`.
    pub(crate) reasons_down: Vec<(String, usize, Option<usize>)>,
    pub(crate) reasons_up: Vec<(String, usize)>,
    pub(crate) separation: Vec<Separation>,
    /// Share of rated, measured transitions where "every gate met" agrees with the thumb.
    pub(crate) agreement: Option<f64>,
    pub(crate) measured_and_rated: usize,
    pub(crate) blind_spots: usize,
    pub(crate) false_alarms: usize,
    /// Skips within 30 s of a transition, by technique of that transition.
    pub(crate) skips_soon_after: Vec<(String, usize)>,
    pub(crate) signals: Vec<(String, usize)>,
}

/// The gates (failure-name prefixes) a down reason points at; empty for reasons no gate
/// measures.
pub(crate) fn gates_of(reason: Reason) -> &'static [&'static str] {
    match reason {
        Reason::LevelDipped => &["hole", "exit below body", "entry below body"],
        Reason::LevelJumped => &["jump"],
        Reason::OffBeat => &["beat offset", "downbeats"],
        Reason::KeysClash => &["key clash"],
        Reason::BassMuddy => &["bass clash"],
        Reason::WrongMoment | Reason::CutGoodPart => &["exit or entry off the phrase"],
        _ => &[],
    }
}

fn name<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn tempo_bucket(r: &TransitionRecord) -> String {
    match (&r.spec.tempo, r.from.bpm, r.to.bpm) {
        (TempoPlan::Synced { .. }, Some(a), Some(b)) => {
            let gap = [1.0, 2.0, 0.5]
                .iter()
                .map(|k| ((b / k) - a).abs() / a)
                .fold(f64::INFINITY, f64::min);
            if gap < 0.02 {
                "synced, under 2 % apart".into()
            } else if gap < 0.06 {
                "synced, 2 to 6 % apart".into()
            } else {
                "synced, 6 % or more apart".into()
            }
        }
        (TempoPlan::Synced { .. }, _, _) => "synced".into(),
        _ => "not beat-matched".into(),
    }
}

fn key_bucket(r: &TransitionRecord) -> String {
    key_codes_bucket(r.from.key_code.as_deref(), r.to.key_code.as_deref())
}

/// How two recorded key codes relate: Open Key codes, or number-and-letter codes in records
/// from before ADR 0041 (either may meet the other).
fn key_codes_bucket(from: Option<&str>, to: Option<&str>) -> String {
    let parse = |s: Option<&str>| s.and_then(|c| c.parse::<CirclePosition>().ok());
    match (parse(from), parse(to)) {
        (Some(a), Some(b)) => match a.relation(b) {
            KeyRelation::Same => "same key".into(),
            KeyRelation::Adjacent => "adjacent".into(),
            KeyRelation::Relative => "relative".into(),
            KeyRelation::Clash => "clash".into(),
        },
        _ => "no key".into(),
    }
}

/// The numeric measurements compared against verdicts: name, value (larger is worse).
fn measurements(m: &MeasuredLine) -> Vec<(&'static str, Option<f64>)> {
    let c = &m.measured.scorecard;
    vec![
        ("hole (LU)", Some(f64::from(c.hole_lu))),
        ("jump (dB)", Some(f64::from(c.jump_db))),
        ("exit below body (LU)", Some(f64::from(c.exit_lu))),
        ("entry below body (LU)", Some(f64::from(c.entry_lu))),
        ("bass clash (beats)", Some(f64::from(c.bass_clash_beats))),
        ("beat offset, median (ms)", c.beat_median_ms.map(f64::from)),
        ("key clash (s)", c.key_clash_s.map(f64::from)),
        ("stretch (%)", Some(c.max_stretch * 100.0)),
        ("predicted hole (LU)", c.predicted_hole_lu.map(f64::from)),
        ("predicted jump (dB)", c.predicted_jump_db.map(f64::from)),
        ("score (100 − score)", Some(100.0 - f64::from(c.score))),
    ]
}

/// P(down worse than up), ties counting half.
pub(crate) fn auc(ups: &[f64], downs: &[f64]) -> Option<f64> {
    if ups.is_empty() || downs.is_empty() {
        return None;
    }
    let mut wins = 0.0;
    for d in downs {
        for u in ups {
            if d > u {
                wins += 1.0;
            } else if (d - u).abs() < 1e-12 {
                wins += 0.5;
            }
        }
    }
    Some(wins / (ups.len() * downs.len()) as f64)
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn failed(m: &MeasuredLine, prefixes: &[&str]) -> bool {
    m.measured
        .scorecard
        .failures
        .iter()
        .any(|f| prefixes.iter().any(|p| f.starts_with(p)))
}

/// A group's approval by a key, in first-seen order.
fn group<'a>(
    rated: &[(&'a TransitionRecord, &'a FeedbackLine)],
    key: impl Fn(&TransitionRecord) -> String,
) -> Vec<(String, Approval)> {
    let mut out: Vec<(String, Approval)> = Vec::new();
    for (r, f) in rated {
        let k = key(r);
        match out.iter_mut().find(|(n, _)| *n == k) {
            Some((_, a)) => a.add(is_up(f)),
            None => {
                let mut a = Approval::default();
                a.add(is_up(f));
                out.push((k, a));
            }
        }
    }
    out
}

/// Computes the summary.
pub(crate) fn summarize(log: &Log) -> FeedbackSummary {
    let rated: Vec<(&TransitionRecord, &FeedbackLine)> = log.rated().collect();
    let mut s = FeedbackSummary {
        played: log.records.len(),
        rated: rated.len(),
        coverage: (!log.records.is_empty()).then(|| rated.len() as f64 / log.records.len() as f64),
        ..FeedbackSummary::default()
    };
    for (_, f) in &rated {
        s.overall.add(is_up(f));
    }
    s.builds = group(&rated, |r| {
        format!("{} · planner {}", r.build.commit, r.build.planner_version)
    });
    s.by_technique = group(&rated, |r| name(&r.spec.template));
    s.by_cause = group(&rated, |r| name(&r.cause));
    s.by_tempo = group(&rated, tempo_bucket);
    s.by_key = group(&rated, key_bucket);

    let mut down: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut up: BTreeMap<String, usize> = BTreeMap::new();
    for (r, f) in &rated {
        let m = log.measured.get(&r.id);
        for reason in &f.reasons {
            if f.verdict == dj_server::Verdict::Down {
                let e = down.entry(name(reason)).or_default();
                e.0 += 1;
                let gates = gates_of(*reason);
                if let (Some(m), false) = (m, gates.is_empty()) {
                    e.1 += 1;
                    if !failed(m, gates) {
                        e.2 += 1;
                    }
                }
            } else {
                *up.entry(name(reason)).or_default() += 1;
            }
        }
    }
    s.reasons_down = down
        .into_iter()
        .map(|(k, (n, measured, passed))| (k, n, (measured > 0).then_some(passed)))
        .collect();
    s.reasons_up = up.into_iter().collect();

    let measured: Vec<(&MeasuredLine, bool)> = rated
        .iter()
        .filter_map(|(r, f)| log.measured.get(&r.id).map(|m| (m, is_up(f))))
        .collect();
    s.measured_and_rated = measured.len();
    if !measured.is_empty() {
        let agree = measured.iter().filter(|(m, up)| m.passed == *up).count();
        s.agreement = Some(agree as f64 / measured.len() as f64);
        s.blind_spots = measured.iter().filter(|(m, up)| !up && m.passed).count();
        s.false_alarms = measured.iter().filter(|(m, up)| *up && !m.passed).count();
        let names: Vec<&str> = measurements(measured[0].0).iter().map(|x| x.0).collect();
        for (k, n) in names.iter().enumerate() {
            let (mut ups, mut downs) = (Vec::new(), Vec::new());
            for (m, up) in &measured {
                if let Some(v) = measurements(m)[k].1 {
                    if *up {
                        ups.push(v);
                    } else {
                        downs.push(v);
                    }
                }
            }
            s.separation.push(Separation {
                measurement: (*n).to_owned(),
                mean_up: mean(&ups),
                mean_down: mean(&downs),
                auc: auc(&ups, &downs),
                n: ups.len() + downs.len(),
            });
        }
    }

    let template_of: HashMap<&str, String> = log
        .records
        .iter()
        .map(|r| (r.id.as_str(), name(&r.spec.template)))
        .collect();
    let mut soon: BTreeMap<String, usize> = BTreeMap::new();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for sig in &log.signals {
        *kinds.entry(name(&sig.signal)).or_default() += 1;
        if sig.soon_after_transition
            && let Some(t) = sig
                .last_transition
                .as_deref()
                .and_then(|id| template_of.get(id))
        {
            *soon.entry(t.clone()).or_default() += 1;
        }
    }
    s.skips_soon_after = soon.into_iter().collect();
    s.signals = kinds.into_iter().collect();
    s
}

fn pct(x: Option<f64>) -> String {
    x.map_or("—".into(), |v| format!("{:.0} %", v * 100.0))
}

fn approval_cell(a: &Approval) -> String {
    format!(
        "{} <span class=\"muted\">({:.0} to {:.0} %, {} up, {} down)</span>",
        pct(a.approval),
        a.interval.0 * 100.0,
        a.interval.1 * 100.0,
        a.up,
        a.down
    )
}

fn table(o: &mut String, title: &str, rows: &[(String, Approval)], compare: bool) {
    let _ = write!(
        o,
        "<h2>{}</h2><table><tr><th></th><th>approval</th></tr>",
        escape(title)
    );
    for (k, a) in rows {
        let note = if compare && a.n() < MIN_TO_COMPARE {
            " <span class=\"muted\">not enough ratings to compare</span>"
        } else {
            ""
        };
        let _ = write!(
            o,
            "<tr><td>{}</td><td>{}{note}</td></tr>",
            escape(k),
            approval_cell(a)
        );
    }
    o.push_str("</table>");
}

fn row_list(o: &mut String, log: &Log, title: &str, pick: impl Fn(&MeasuredLine, bool) -> bool) {
    let _ = write!(
        o,
        "<h2>{}</h2><table><tr><th>id</th><th>technique</th><th>songs</th><th>reasons</th><th>measured</th></tr>",
        escape(title)
    );
    for (r, f) in log.rated() {
        let Some(m) = log.measured.get(&r.id) else {
            continue;
        };
        if !pick(m, is_up(f)) {
            continue;
        }
        let c = &m.measured.scorecard;
        let _ = write!(
            o,
            "<tr><td>{}</td><td>{}</td><td>{} → {}</td><td>{}</td><td>hole {:.1} LU, jump {:.1} dB, exit {:.1}, entry {:.1}, bass {:.1}{}</td></tr>",
            escape(&r.id),
            escape(&name(&r.spec.template)),
            escape(&r.from.name),
            escape(&r.to.name),
            escape(&f.reasons.iter().map(name).collect::<Vec<_>>().join(", ")),
            c.hole_lu,
            c.jump_db,
            c.exit_lu,
            c.entry_lu,
            c.bass_clash_beats,
            if c.failures.is_empty() {
                String::new()
            } else {
                format!("; failed: {}", escape(&c.failures.join("; ")))
            }
        );
    }
    o.push_str("</table>");
}

/// Renders `report.html`.
pub(crate) fn html(log: &Log, s: &FeedbackSummary) -> String {
    let mut o = String::from(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Feedback report</title><style>
:root{color-scheme:light dark;--bg:#fff;--fg:#111;--muted:#666;--line:#ddd}
@media (prefers-color-scheme:dark){:root{--bg:#111418;--fg:#eef2f7;--muted:#9aa5b1;--line:#2c3440}}
body{background:var(--bg);color:var(--fg);font:15px/1.45 system-ui,sans-serif;margin:0 auto;max-width:1000px;padding:16px}
table{border-collapse:collapse;width:100%;font-variant-numeric:tabular-nums}td,th{border-bottom:1px solid var(--line);padding:4px 6px;text-align:left;vertical-align:top}
.muted{color:var(--muted)}h2{margin-top:28px}
</style></head><body><h1>Feedback report</h1>"#,
    );
    let _ = write!(
        o,
        "<p><strong>{}</strong> transitions played, <strong>{}</strong> rated by the host (coverage {}). Approval {}.</p>\
         <p class=\"muted\">Approval is thumbs up over all thumbs, with its 95 % Wilson interval. Builds are compared only with {MIN_TO_COMPARE} or more ratings each; telling 60 % from 75 % takes about 150 each.</p>",
        s.played,
        s.rated,
        pct(s.coverage),
        approval_cell(&s.overall)
    );
    table(&mut o, "Over time: by build", &s.builds, true);
    table(&mut o, "By technique", &s.by_technique, false);
    table(&mut o, "By cause", &s.by_cause, false);
    table(&mut o, "By tempo relation", &s.by_tempo, false);
    table(&mut o, "By key relation", &s.by_key, false);
    o.push_str("<h2>Reasons</h2><table><tr><th>down</th><th>count</th><th>its measurement passed</th></tr>");
    for (k, n, passed) in &s.reasons_down {
        let _ = write!(
            o,
            "<tr><td>{}</td><td>{n}</td><td>{}</td></tr>",
            escape(k),
            passed.map_or("no gate measures it".into(), |p| format!("{p} times"))
        );
    }
    o.push_str("</table><table><tr><th>up</th><th>count</th></tr>");
    for (k, n) in &s.reasons_up {
        let _ = write!(o, "<tr><td>{}</td><td>{n}</td></tr>", escape(k));
    }
    o.push_str("</table>");
    let _ = write!(
        o,
        "<h2>Measurements against verdicts</h2><p>{} rated transitions are measured. The scorecard's verdict (every gate met, or not) agrees with the thumb {}.</p>\
         <table><tr><th>measurement</th><th>mean, up</th><th>mean, down</th><th>separation (AUC)</th><th>n</th></tr>",
        s.measured_and_rated,
        pct(s.agreement)
    );
    let f = |x: Option<f64>| x.map_or("—".into(), |v| format!("{v:.2}"));
    for m in &s.separation {
        let _ = write!(
            o,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape(&m.measurement),
            f(m.mean_up),
            f(m.mean_down),
            f(m.auc),
            m.n
        );
    }
    o.push_str("</table><p class=\"muted\">AUC: the chance a thumbs-down transition measures worse than a thumbs-up one. 0.5 separates nothing; near 1 a gate or a cost on it is justified.</p>");
    row_list(
        &mut o,
        log,
        &format!(
            "Blind spots ({}): thumbs down, every gate met. A measurement is missing.",
            s.blind_spots
        ),
        |m, up| !up && m.passed,
    );
    row_list(
        &mut o,
        log,
        &format!(
            "False alarms ({}): thumbs up, a gate failed. A gate is wrong.",
            s.false_alarms
        ),
        |m, up| up && !m.passed,
    );
    o.push_str("<h2>Signals</h2><table><tr><th>signal</th><th>count</th></tr>");
    for (k, n) in &s.signals {
        let _ = write!(o, "<tr><td>{}</td><td>{n}</td></tr>", escape(k));
    }
    o.push_str("</table><table><tr><th>skips within 30 s after a transition, by its technique</th><th>count</th></tr>");
    for (k, n) in &s.skips_soon_after {
        let _ = write!(o, "<tr><td>{}</td><td>{n}</td></tr>", escape(k));
    }
    o.push_str("</table></body></html>\n");
    o
}

#[allow(clippy::print_stdout)]
pub(crate) fn run(args: ReportArgs) -> anyhow::Result<ExitCode> {
    let dir = state_dir(args.state_dir.as_deref());
    let log = Log::read(&dir)?;
    let s = summarize(&log);
    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("creating {}", args.out.display()))?;
    std::fs::write(args.out.join("report.html"), html(&log, &s))?;
    std::fs::write(
        args.out.join("summary.json"),
        serde_json::to_string_pretty(&s)?,
    )?;
    println!(
        "{} played, {} rated (coverage {}); approval {} ({:.0} to {:.0} %); {} blind spots, {} false alarms",
        s.played,
        s.rated,
        pct(s.coverage),
        pct(s.overall.approval),
        s.overall.interval.0 * 100.0,
        s.overall.interval.1 * 100.0,
        s.blind_spots,
        s.false_alarms
    );
    if log.unreadable > 0 {
        println!("{} lines could not be read", log.unreadable);
    }
    println!("report: {}", args.out.join("report.html").display());
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_codes_of_old_and_new_records_compare() {
        assert_eq!(key_codes_bucket(Some("1m"), Some("8A")), "same key");
        assert_eq!(key_codes_bucket(Some("8A"), Some("10B")), "clash");
        assert_eq!(key_codes_bucket(Some("1m"), Some("2m")), "adjacent");
        assert_eq!(key_codes_bucket(Some("1d"), Some("8A")), "relative");
        assert_eq!(key_codes_bucket(None, Some("1m")), "no key");
    }

    #[test]
    fn wilson_matches_known_values() {
        let (lo, hi) = wilson(7, 10);
        assert!(
            (lo - 0.3968).abs() < 1e-3 && (hi - 0.8922).abs() < 1e-3,
            "{lo} {hi}"
        );
        let (lo, hi) = wilson(70, 100);
        assert!(
            (lo - 0.6041).abs() < 1e-3 && (hi - 0.7810).abs() < 1e-3,
            "{lo} {hi}"
        );
        assert_eq!(wilson(0, 0), (0.0, 1.0));
        let (lo, hi) = wilson(0, 5);
        assert!(lo == 0.0 && hi > 0.4);
    }

    /// A log from a fixture set (synthetic songs): four transitions, three rated (down with
    /// level_dipped and too_abrupt, up with smooth, down with wrong_song), all measured.
    fn sample() -> Log {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/feedback-sample");
        Log::read(&dir).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_sample_log_gives_the_known_numbers() {
        let log = sample();
        assert_eq!(log.unreadable, 0);
        let s = summarize(&log);
        assert_eq!((s.played, s.rated), (4, 3));
        assert_eq!((s.overall.up, s.overall.down), (1, 2));
        let (lo, hi) = s.overall.interval;
        assert!(
            (lo - 0.0615).abs() < 1e-3 && (hi - 0.7923).abs() < 1e-3,
            "{lo} {hi}"
        );
        assert_eq!(s.builds.len(), 1);
        assert_eq!(s.measured_and_rated, 3);
        let reasons: Vec<&str> = s.reasons_down.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(reasons, ["level_dipped", "too_abrupt", "wrong_song"]);
        // wrong_song and too_abrupt have no gate; level_dipped does.
        assert!(
            s.reasons_down
                .iter()
                .any(|r| r.0 == "level_dipped" && r.2.is_some())
        );
        assert!(
            s.reasons_down
                .iter()
                .any(|r| r.0 == "wrong_song" && r.2.is_none())
        );
        assert_eq!(s.reasons_up, [("smooth".to_owned(), 1)]);
        assert!(s.agreement.is_some());
        assert_eq!(
            s.blind_spots + s.false_alarms,
            3 - (s.agreement.unwrap_or(0.0) * 3.0).round() as usize
        );
        assert!(s.signals.iter().any(|(k, n)| k == "sooner" && *n == 3));
        let html = html(&log, &s);
        assert!(html.contains("Blind spots") && html.contains("False alarms"));
        assert!(html.contains("not enough ratings to compare"));
    }

    #[test]
    fn auc_counts_ties_half() {
        assert_eq!(auc(&[1.0, 2.0], &[3.0, 4.0]), Some(1.0));
        assert_eq!(auc(&[3.0], &[1.0]), Some(0.0));
        assert_eq!(auc(&[1.0], &[1.0]), Some(0.5));
        assert_eq!(auc(&[], &[1.0]), None);
    }

    #[test]
    fn every_measured_down_reason_points_at_a_gate_name_the_scorecard_uses() {
        for r in Reason::ALL {
            for g in gates_of(r) {
                assert!(
                    [
                        "hole",
                        "jump",
                        "exit below body",
                        "entry below body",
                        "bass clash",
                        "beat offset",
                        "downbeats",
                        "key clash",
                        "exit or entry off the phrase"
                    ]
                    .contains(g)
                );
            }
        }
    }
}

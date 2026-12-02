//! Writing an audit: `audit.json` (every number) and `report.html` (curves, scorecards and
//! audio clips, worst transition first), plus an aggregate summary with no names in it.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::meter::{Curves, FLOOR_DB};
use crate::run::{Audit, AuditError, AuditTransition};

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
    /// How well the library is analysed for mixing, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<crate::library::AnalysisSummary>,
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
    summarize_transitions(&a.transitions)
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
        analysis: None,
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
    if let Some(a) = &s.analysis {
        o.push_str(&crate::library::analysis_text(a));
    }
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
             <tr><td>S9 key clash</td><td>{} s</td><td>S10 on the phrase</td><td>{}</td></tr>\
             <tr><td>S11 vocal cut</td><td>{}</td><td>S12 stretch / pitch</td><td>{:.1} % / {:.1} st</td></tr>\
             <tr><td>body levels</td><td>{:.1} / {:.1} LUFS</td><td>start · pivot · end</td><td>{:.1} · {:.1} · {:.1} s</td></tr></table></section>",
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
            yes_no(c.vocal_cut.map(|v| !v)),
            c.max_stretch * 100.0,
            c.max_pitch,
            ta.body_lufs,
            tb.body_lufs,
            t.start_s,
            t.pivot_s,
            t.end_s
        );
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

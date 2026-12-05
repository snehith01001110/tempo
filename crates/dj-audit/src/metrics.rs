//! The scorecard (plan section 4, ADR 0022): what makes a transition good, in numbers.
//!
//! Every metric is a pure function of measured curves and of what the timeline says (where
//! downbeats land, which keys play). The planner's predictions (TR-09) are judged against
//! these definitions.

use serde::{Deserialize, Serialize};

use crate::meter::{Curves, FLOOR_DB, ONSET_STEP_S, STEP_S, integrated, power_mean, quantile};

/// Thresholds a transition must meet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gates {
    /// S1: deepest dip below the quieter song's body level, LU.
    pub hole_lu: f32,
    /// S2: largest rise over half a second beyond the songs' own, dB.
    pub jump_db: f32,
    /// S2 where the technique declares a drop (a cut or a drop on the one), dB.
    pub drop_jump_db: f32,
    /// S3: how far below its body level the outgoing song may be when it is left, LU.
    pub exit_lu: f32,
    /// S4: how far below its body level the incoming song may be when it has arrived, LU.
    pub entry_lu: f32,
    /// S5: time both basslines are at full level, beats.
    pub bass_clash_beats: f32,
    /// S6: time both vocals sing, bars.
    pub vocal_clash_bars: f32,
    /// S7: median offset between the two drum parts in a synced technique, ms.
    pub beat_median_ms: f32,
    /// S7: worst bar's offset, ms.
    pub beat_worst_ms: f32,
    /// S9: time keys that clash on the circle of fifths are both audible, seconds.
    pub key_clash_s: f32,
    /// S12: tempo change applied to audible material.
    pub max_stretch: f64,
    /// S12: pitch shift, semitones.
    pub max_pitch: f64,
    /// S16: a declared moment lands on its downbeat within this, ms.
    #[serde(default = "default_impact_landing_ms")]
    pub impact_landing_ms: f32,
    /// S17: energy around a seam at most this far above the 50 ms before it, dB.
    #[serde(default = "default_seam_rise_db")]
    pub seam_rise_db: f32,
}

fn default_impact_landing_ms() -> f32 {
    25.0
}

fn default_seam_rise_db() -> f32 {
    6.0
}

impl Default for Gates {
    fn default() -> Self {
        Self {
            hole_lu: 3.0,
            jump_db: 4.0,
            drop_jump_db: 8.0,
            exit_lu: 4.0,
            entry_lu: 4.0,
            bass_clash_beats: 1.0,
            vocal_clash_bars: 0.5,
            beat_median_ms: 12.0,
            beat_worst_ms: 25.0,
            key_clash_s: 2.0,
            max_stretch: 0.08,
            max_pitch: 2.0,
            impact_landing_ms: default_impact_landing_ms(),
            seam_rise_db: default_seam_rise_db(),
        }
    }
}

/// What the timeline and analysis say about a transition, beside its audio.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TransitionMeasure {
    /// Output time the transition starts changing anything audible, seconds.
    pub start_s: f64,
    /// Output time its main part starts: `start_s`, except after a tease (TX-08), where it is
    /// the real entry's. S2 compares the mix with each song's own rises over a stretch as long
    /// as the transition from here (as long as a tease and all would reach back into the
    /// outgoing song's own entry).
    pub main_start_s: f64,
    /// Where the outgoing song starts to leave, when not `start_s`: a double drop (TX-09)
    /// plays A's drop, without its low end and under B's, until A fades over the last bar.
    /// S3 then reads the mix over the 8 s before that fade (both drops: what A is left in),
    /// not A's breakdown before both drops start, nor A alone, which the double drop holds
    /// down by design.
    pub exit_s: Option<f64>,
    /// Output time of the pivot, seconds.
    pub pivot_s: f64,
    /// Output time the outgoing song is fully out, seconds.
    pub outgoing_end_s: f64,
    /// Output time the transition is over (including an echo tail), seconds.
    pub end_s: f64,
    /// A beat-synced technique (both songs' beats meant to coincide).
    pub synced: bool,
    /// The technique is meant to land with a jump (a cut, a drop on the one).
    pub declares_drop: bool,
    /// The technique is meant to arrive quiet and build.
    pub declares_build: bool,
    /// Beat period around the transition, seconds of output.
    pub beat_s: f64,
    /// The outgoing song's beats, in output time.
    pub a_beats_s: Vec<f64>,
    /// The outgoing song's downbeats, in output time.
    pub a_downbeats_s: Vec<f64>,
    /// The incoming song's downbeats, in output time.
    pub b_downbeats_s: Vec<f64>,
    /// The outgoing song is left on one of its phrase boundaries.
    pub exit_on_phrase: Option<bool>,
    /// The incoming song enters on one of its phrase boundaries.
    pub entry_on_phrase: Option<bool>,
    /// Whether the two keys clash on the circle of fifths (after any pitch shift); `None` when
    /// either key is unknown.
    pub keys_clash: Option<bool>,
    /// Largest tempo change applied to either song while audible in the transition (0.03 is
    /// 3 % faster or slower).
    pub max_stretch: f64,
    /// Largest pitch shift applied, semitones.
    pub max_pitch: f64,
    /// The planner's predicted S1 and S2 (LU, dB), checked against these measurements (S15).
    pub predicted: Option<(f64, f64)>,
    /// The planner's predicted S5 (beats), checked against the measurement (S15, TX-01).
    pub predicted_bass_clash_beats: Option<f64>,
    /// The technique declares a moment that lands (a drop, a cut, a reset) at `pivot_s`, on the
    /// incoming song's downbeat: S16 judges it. No technique declares one until TX-02.
    pub declares_moment: bool,
    /// The technique carries the outgoing vocal out on purpose (an echo-out): never an S11 cut.
    pub echoes_out: bool,
    /// The outgoing song's vocal lines, in output time, when known (S6, S11).
    pub a_vocal_lines: Option<Vec<(f64, f64)>>,
    /// The incoming song's vocal lines, in output time, when known (S6).
    pub b_vocal_lines: Option<Vec<(f64, f64)>>,
    /// Output spans where the outgoing song's pitched stems (bass, other, vocals) are all
    /// silent, its stems played (TX-06): no key clash there (S9). Empty without stems.
    pub a_tonal_off: Vec<(f64, f64)>,
    /// The same for the incoming song.
    pub b_tonal_off: Vec<(f64, f64)>,
    /// S17: the rise at each seam (a loop's wrap, a jump; ADR 0025) inside the transition, dB,
    /// measured on the rendered mix at the middle of the jump's crossfade
    /// ([`crate::seams::SeamTaps`]). Empty when neither clip jumps there.
    pub seam_rises_db: Vec<f32>,
}

/// A transition's measurements, and what failed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scorecard {
    /// S1: dip below the quieter song's body level, LU (positive is a hole).
    pub hole_lu: f32,
    /// S2: the mix's largest rise in momentary loudness over half a second around the
    /// transition, beyond the larger of the two songs' own largest rises nearby, dB.
    pub jump_db: f32,
    /// The mix's largest rise around the transition, before that comparison, dB.
    #[serde(default)]
    pub mix_jump_db: f32,
    /// The larger of the songs' own largest rises next to the transition, dB.
    #[serde(default)]
    pub own_jump_db: f32,
    /// S3: outgoing song's body level minus its level over the 8 s before the transition, LU.
    pub exit_lu: f32,
    /// S4: incoming song's body level minus its level over the 8 s after, LU.
    pub entry_lu: f32,
    /// S5: time both bass bands are within 6 dB of their body level, beats.
    pub bass_clash_beats: f32,
    /// S6: time both vocals sing, bars (`None` without vocal lines for both songs).
    pub vocal_clash_bars: Option<f32>,
    /// S7: median offset between the drum parts in a synced technique, ms.
    pub beat_median_ms: Option<f32>,
    /// S7: worst bar, ms.
    pub beat_worst_ms: Option<f32>,
    /// S7: rise of the weaker song's typical hit at the beat, dB. Below `MIN_HIT_RISE_DB`
    /// there are no hits to align, and S7 is not judged.
    #[serde(default)]
    pub beat_hits_db: Option<f32>,
    /// S8: the incoming song's downbeats land on the outgoing song's (synced techniques).
    pub downbeats_match: Option<bool>,
    /// S9: time keys that clash on the circle of fifths are both audible, seconds (`None`
    /// when a key is unknown).
    pub key_clash_s: Option<f32>,
    /// S10: exit and entry on phrase boundaries.
    pub on_phrase: Option<bool>,
    /// S11: the outgoing vocal is cut mid-line (`None` without the outgoing song's vocal
    /// lines).
    pub vocal_cut: Option<bool>,
    /// S12: largest tempo change applied to audible material.
    pub max_stretch: f64,
    /// S12: largest pitch shift, semitones.
    pub max_pitch: f64,
    /// S15: the planner's predicted hole, LU.
    #[serde(default)]
    pub predicted_hole_lu: Option<f32>,
    /// S15: the planner's predicted jump, dB.
    #[serde(default)]
    pub predicted_jump_db: Option<f32>,
    /// S15: the planner's predicted bass clash, beats.
    #[serde(default)]
    pub predicted_bass_clash_beats: Option<f32>,
    /// S16: how a declared moment lands (`None` when the technique declares none).
    #[serde(default)]
    pub impact: Option<Impact>,
    /// S17: the largest rise at a seam, dB (`None` without seams).
    #[serde(default)]
    pub seam_rise_db: Option<f32>,
    /// Gates not met, in words.
    pub failures: Vec<String>,
    /// 0 to 100 for ranking: 100 meets every gate with room to spare.
    pub score: f32,
}

/// A song's body level: what it sounds like when it is going (70th percentile of its
/// short-term loudness, silence ignored, or its integrated loudness if higher), as analysis
/// defines it (ADR 0023): a played part that is mostly quiet stretches (breakdowns, a kick
/// outro) would otherwise put the body in them, 10 dB or more under its drops.
pub fn body_level(c: &Curves) -> f32 {
    body_of(&c.short_term, &c.momentary)
}

/// [`body_level`] from a stretch of short-term and momentary loudness.
pub fn body_of(short_term: &[f32], momentary: &[f32]) -> f32 {
    quantile(short_term, 0.7).max(integrated(momentary))
}

/// A song's body bass level (70th percentile of its bass band).
pub fn body_bass(c: &Curves) -> f32 {
    quantile(&c.bass, 0.7)
}

/// Momentary values of `c` over output times `from..=to`.
fn span(values: &[f32], c: &Curves, from: f64, to: f64) -> Vec<f32> {
    let r = c.range(from, to);
    values.get(r).map(<[f32]>::to_vec).unwrap_or_default()
}

/// Value of a curve at output time `t`, or the floor outside it.
fn at(values: &[f32], c: &Curves, t: f64) -> f32 {
    if t < c.start_s - STEP_S / 2.0 {
        return FLOOR_DB;
    }
    let i = ((t - c.start_s) / STEP_S).round() as usize;
    values.get(i).copied().unwrap_or(FLOOR_DB)
}

/// S1: how far the mix dips below the quieter song's body level, over 1.5 s windows.
pub fn hole(mix: &Curves, body_a: f32, body_b: f32, from: f64, to: f64) -> f32 {
    let window = (1.5 / STEP_S).round() as usize;
    let m = span(&mix.momentary, mix, from, to);
    if m.is_empty() {
        return 0.0;
    }
    let lowest = if m.len() <= window {
        power_mean(&m)
    } else {
        m.windows(window)
            .map(power_mean)
            .fold(f32::INFINITY, f32::min)
    };
    body_a.min(body_b) - lowest
}

/// The largest rise in momentary loudness over half a second within `from..=to`.
pub fn jump(mix: &Curves, from: f64, to: f64) -> f32 {
    jump_touching(mix, from, to, f64::NEG_INFINITY, f64::INFINITY)
}

/// The momentary meter's window, seconds: a song that stops still reads for this long.
pub const METER_WINDOW_S: f64 = 0.4;

/// The largest rise in momentary loudness over half a second within `from..=to` that
/// touches `lo..=hi`: begins by `hi` and ends from `lo` on. Outside the span both songs
/// sound in, a rise is one song's own (S2).
pub fn jump_touching(mix: &Curves, from: f64, to: f64, lo: f64, hi: f64) -> f32 {
    let lag = (0.5 / STEP_S).round() as usize;
    let r = mix.range(from, to);
    let first = r.start;
    let Some(m) = mix.momentary.get(r) else {
        return 0.0;
    };
    if m.len() <= lag {
        return 0.0;
    }
    let time = |i: usize| mix.start_s + (first + i) as f64 * STEP_S;
    (0..m.len() - lag)
        .filter(|&i| time(i) <= hi + 1e-9 && time(i + lag) >= lo - 1e-9)
        .map(|i| m[i + lag] - m[i])
        .fold(0.0f32, f32::max)
}

/// S3 and S4: body level minus the level over a span.
pub fn below_body(c: &Curves, body: f32, from: f64, to: f64) -> f32 {
    body - power_mean(&span(&c.momentary, c, from, to))
}

/// S5: time (seconds) both bass bands are within 6 dB of their own body level.
pub fn bass_clash_s(a: &Curves, b: &Curves, bass_a: f32, bass_b: f32, from: f64, to: f64) -> f32 {
    let mut t = from;
    let mut n = 0usize;
    while t <= to {
        if at(&a.bass, a, t) >= bass_a - 6.0 && at(&b.bass, b, t) >= bass_b - 6.0 {
            n += 1;
        }
        t += STEP_S;
    }
    n as f32 * STEP_S as f32
}

/// Seconds over `from..=to` both songs are within `margin` LU of their body level.
pub fn both_audible_s(
    a: &Curves,
    b: &Curves,
    body_a: f32,
    body_b: f32,
    margin: f32,
    from: f64,
    to: f64,
) -> f32 {
    let mut t = from;
    let mut n = 0usize;
    while t <= to {
        if at(&a.momentary, a, t) >= body_a - margin && at(&b.momentary, b, t) >= body_b - margin {
            n += 1;
        }
        t += STEP_S;
    }
    n as f32 * STEP_S as f32
}

/// [`both_audible_s`], not counting times inside any of `except` (output spans).
pub fn both_audible_except_s(
    a: &Curves,
    b: &Curves,
    (body_a, body_b): (f32, f32),
    margin: f32,
    (from, to): (f64, f64),
    except: &[&[(f64, f64)]],
) -> f32 {
    let mut t = from;
    let mut n = 0usize;
    while t <= to {
        let off = except
            .iter()
            .any(|spans| spans.iter().any(|&(s, e)| s <= t && t < e));
        if !off
            && at(&a.momentary, a, t) >= body_a - margin
            && at(&b.momentary, b, t) >= body_b - margin
        {
            n += 1;
        }
        t += STEP_S;
    }
    n as f32 * STEP_S as f32
}

/// Onset values of `c` over output times `from..to`.
fn onset_span(c: &Curves, from: f64, to: f64) -> &[f32] {
    let i = ((from - c.start_s) / ONSET_STEP_S).round();
    let j = ((to - c.start_s) / ONSET_STEP_S).round();
    if i < 0.0 || j <= i {
        return &[];
    }
    let (i, j) = (i as usize, (j as usize).min(c.onset.len()));
    c.onset.get(i..j).unwrap_or(&[])
}

/// Search radius around each beat for the attack that marks it, in ms.
const ATTACK_RADIUS_MS: f64 = 50.0;
/// An attack counts when it rises at least this share of the song's typical beat attack.
const ATTACK_MIN_SHARE: f32 = 0.3;

/// Peaks of the onset envelope this close together (in onset steps) are one hit.
const HIT_MERGE_STEPS: usize = 5;
/// A beat is marked by a hit only when that hit is this much stronger than anything else near
/// the beat; where hats, bass notes and the tail of the previous hit compete, the beat is
/// skipped rather than guessed.
const HIT_DOMINANCE: f32 = 1.6;

/// The hit that marks the beat near `t`: within `ATTACK_RADIUS_MS`, the onset envelope's
/// peaks are merged into hits, and the strongest hit counts if it dominates. Returns its
/// start (its first peak reaching 80 % of its height) and its height. A rise still climbing
/// at the edge of the window is not a peak.
fn attack_near(c: &Curves, t: f64) -> Option<(f64, f32)> {
    let r = ATTACK_RADIUS_MS / 1e3;
    let span = onset_span(c, t - r, t + r);
    let peaks: Vec<(usize, f32)> = (1..span.len().saturating_sub(1))
        .filter(|&i| span[i] > span[i - 1] && span[i] >= span[i + 1] && span[i] > 0.0)
        .map(|i| (i, span[i]))
        .collect();
    // Hits: runs of peaks less than HIT_MERGE_STEPS apart.
    let mut hits: Vec<Vec<(usize, f32)>> = Vec::new();
    for p in peaks {
        match hits.last_mut() {
            Some(h) if h.last().is_some_and(|q| p.0 - q.0 < HIT_MERGE_STEPS) => h.push(p),
            _ => hits.push(vec![p]),
        }
    }
    let height = |h: &Vec<(usize, f32)>| h.iter().map(|p| p.1).fold(0.0f32, f32::max);
    let mut order: Vec<usize> = (0..hits.len()).collect();
    order.sort_by(|&x, &y| height(&hits[y]).total_cmp(&height(&hits[x])));
    let best = &hits[*order.first()?];
    let top = height(best);
    if let Some(&second) = order.get(1)
        && top < HIT_DOMINANCE * height(&hits[second])
    {
        return None;
    }
    let (i, _) = *best.iter().find(|p| p.1 >= 0.8 * top)?;
    let from = ((t - r - c.start_s) / ONSET_STEP_S).round().max(0.0);
    let delay = (crate::meter::ONSET_WINDOW_STEPS - 1) as f64;
    Some((c.start_s + (from + i as f64 - delay) * ONSET_STEP_S, top))
}

/// A hit's time and height.
type Hit = Option<(f64, f32)>;

/// S7 judges only songs with hits to align: the typical hit at the beat must rise at least
/// this much over the 10 ms before it, in dB. Soft or sparse percussion (a few dB) leaves
/// nothing to line up, and comparing it reads noise as offset.
pub const MIN_HIT_RISE_DB: f32 = 6.0;

/// S7's result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatOffset {
    /// Median offset over beats, ms.
    pub median_ms: f32,
    /// Worst bar's median, ms.
    pub worst_ms: f32,
    /// Rise of the weaker song's typical hit at the beat, dB.
    pub hits_db: f32,
}

/// S7: how far apart the two songs' drum hits land, measured at each of the outgoing song's
/// beats (`beats`, output time) inside `from..to` where both songs are clearly audible: each
/// song's strongest attack near the beat, compared. Returns the median over all beats and the
/// worst bar's median (bars of `beats_per_bar` beats), in ms, and how strong the weaker
/// song's hits are, or `None` when fewer than four beats have a clear attack in both songs.
#[allow(clippy::too_many_arguments)]
pub fn beat_offset_ms(
    a: &Curves,
    b: &Curves,
    body_a: f32,
    body_b: f32,
    beats: &[f64],
    beats_per_bar: usize,
    from: f64,
    to: f64,
) -> Option<BeatOffset> {
    let inside: Vec<(usize, f64)> = beats
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, t)| (from..to).contains(t))
        .filter(|(_, t)| {
            at(&a.momentary, a, *t) >= body_a - 15.0 && at(&b.momentary, b, *t) >= body_b - 15.0
        })
        .collect();
    let attacks: Vec<(usize, Hit, Hit)> = inside
        .iter()
        .map(|&(k, t)| (k, attack_near(a, t), attack_near(b, t)))
        .collect();
    // Each song's typical beat attack: the median of its attacks at these beats.
    let typical = |pick: fn(&(usize, Hit, Hit)) -> Option<f32>| {
        let mut v: Vec<f32> = attacks.iter().filter_map(pick).collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    let (ta, tb) = (typical(|x| x.1.map(|p| p.1)), typical(|x| x.2.map(|p| p.1)));
    if ta <= 0.0 || tb <= 0.0 {
        return None;
    }
    let mut per_bar: std::collections::BTreeMap<usize, Vec<f32>> = Default::default();
    let mut all = Vec::new();
    for (k, x, y) in &attacks {
        if let (Some((xa, va)), Some((yb, vb))) = (x, y)
            && *va >= ATTACK_MIN_SHARE * ta
            && *vb >= ATTACK_MIN_SHARE * tb
        {
            let d = ((yb - xa).abs() * 1e3) as f32;
            all.push(d);
            per_bar.entry(k / beats_per_bar.max(1)).or_default().push(d);
        }
    }
    if all.len() < 4 {
        return None;
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let overall = median(&mut all);
    let worst = per_bar
        .values_mut()
        .filter(|v| v.len() >= 2)
        .map(median)
        .fold(overall, f32::max);
    Some(BeatOffset {
        median_ms: overall,
        worst_ms: worst,
        hits_db: 10.0 * ta.min(tb),
    })
}

/// S8: every incoming downbeat inside `from..=to` lands within an eighth of a beat of an
/// outgoing downbeat. `None` when there are none to compare.
pub fn downbeats_match(a: &[f64], b: &[f64], beat_s: f64, from: f64, to: f64) -> Option<bool> {
    let inside: Vec<f64> = b
        .iter()
        .copied()
        .filter(|t| (from..=to).contains(t))
        .collect();
    if inside.is_empty() || a.is_empty() {
        return None;
    }
    Some(inside.iter().all(|tb| {
        a.iter()
            .map(|ta| (ta - tb).abs())
            .fold(f64::INFINITY, f64::min)
            <= beat_s / 8.0
    }))
}

/// S16's result: how a declared moment lands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Impact {
    /// How far the incoming song's hit lands from its downbeat, ms (`None`: no clear hit).
    pub landing_ms: Option<f32>,
    /// The incoming song's body level minus its level over its first bar, LU.
    pub first_bar_below_body_lu: f32,
    /// Time until its low band is back within 6 dB of its body bass, beats (`None`: not
    /// within the first bar).
    pub bass_back_beats: Option<f32>,
}

impl Impact {
    /// The moment lands: on the downbeat within `landing_ms`, the first bar within 2 LU of body,
    /// the low band back within one beat.
    pub fn lands(&self, landing_ms: f32) -> bool {
        self.landing_ms.is_some_and(|ms| ms <= landing_ms)
            && self.first_bar_below_body_lu <= 2.0
            && self.bass_back_beats.is_some_and(|b| b <= 1.0)
    }
}

/// S16: how the incoming song `b` (alone, with its onset envelope) lands at output time
/// `land_s`, its downbeat, with beats of `beat_s` seconds.
pub fn impact(b: &Curves, body_b: f32, bass_b: f32, land_s: f64, beat_s: f64) -> Impact {
    let landing_ms = attack_near(b, land_s).map(|(t, _)| ((t - land_s).abs() * 1e3) as f32);
    let bar = 4.0 * beat_s;
    let first_bar_below_body_lu = body_b - power_mean(&span(&b.momentary, b, land_s, land_s + bar));
    let mut bass_back_beats = None;
    let mut t = land_s;
    while t <= land_s + bar {
        if at(&b.bass, b, t) >= bass_b - 6.0 {
            bass_back_beats = Some(((t - land_s) / beat_s.max(1e-3)) as f32);
            break;
        }
        t += STEP_S;
    }
    Impact {
        landing_ms,
        first_bar_below_body_lu,
        bass_back_beats,
    }
}

/// S17: the rise of energy at a seam (a loop's wrap or a jump inside a clip) at sample `at` of
/// `samples` (mono, `sr` Hz): the mean square over the 5 ms around it against the 50 ms before
/// that, dB. A click reads high; a seam in a steady sound reads 0. `None` too near the start.
pub fn seam_rise_db(samples: &[f32], sr: u32, at: usize) -> Option<f32> {
    let half = (0.0025 * f64::from(sr)).round() as usize;
    let before = (0.05 * f64::from(sr)).round() as usize;
    let (a, b) = (at.checked_sub(half + before)?, at.checked_sub(half)?);
    let end = (at + half).min(samples.len());
    if end <= b {
        return None;
    }
    let ms =
        |s: &[f32]| s.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / s.len().max(1) as f64;
    let (near, prior) = (ms(&samples[b..end]), ms(&samples[a..b]));
    Some((10.0 * ((near + 1e-12) / (prior + 1e-12)).log10()) as f32)
}

/// Gates not met, and how far: the score's penalty.
#[derive(Default)]
struct Failures {
    list: Vec<String>,
    penalty: f32,
}

impl Failures {
    fn fail(&mut self, what: String, penalty: f32) {
        self.list.push(what);
        self.penalty += penalty;
    }

    fn over(&mut self, name: &str, value: f32, gate: f32, unit: &str, weight: f32) {
        if value > gate {
            self.fail(
                format!("{name} {value:.1} {unit} (gate {gate:.1})"),
                weight * (value - gate),
            );
        }
    }
}

/// The two songs' body levels a scorecard is measured against: what each sounds like when it
/// is going, alone, over the whole of what it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bodies {
    /// The outgoing song's body level, LUFS.
    pub a: f32,
    /// The incoming song's body level, LUFS.
    pub b: f32,
    /// The outgoing song's body bass level, dB.
    pub bass_a: f32,
    /// The incoming song's body bass level, dB.
    pub bass_b: f32,
}

impl Bodies {
    /// From each song's curves over the whole of what it plays.
    pub fn of(a: &Curves, b: &Curves) -> Self {
        Self {
            a: body_level(a),
            b: body_level(b),
            bass_a: body_bass(a),
            bass_b: body_bass(b),
        }
    }
}

/// Measures a transition from the mix, each song alone, and what the timeline says.
pub fn score(
    m: &TransitionMeasure,
    mix: &Curves,
    a: &Curves,
    b: &Curves,
    gates: &Gates,
) -> Scorecard {
    score_with(m, mix, a, b, Bodies::of(a, b), gates)
}

/// [`score`] with the body levels given: an audition renders each song only around the
/// transition, so its body comes from elsewhere (TX-04). Every other number is measured the
/// same way.
pub fn score_with(
    m: &TransitionMeasure,
    mix: &Curves,
    a: &Curves,
    b: &Curves,
    bodies: Bodies,
    gates: &Gates,
) -> Scorecard {
    let (body_a, body_b) = (bodies.a, bodies.b);
    let (bass_a, bass_b) = (bodies.bass_a, bodies.bass_b);
    let hole_lu = hole(mix, body_a, body_b, m.start_s, m.end_s);
    // S2: the mix's largest rise around the transition beyond what the songs do on their own:
    // each song's largest rise over an equally long stretch just outside it (A before, B
    // after). Songs swing several dB from beat to beat; that is not the transition's doing.
    let (from, to) = (m.start_s - 1.0, m.end_s + 2.0);
    let span = to - (m.main_start_s.max(m.start_s) - 1.0);
    // A rise that begins once the outgoing song (and its echo) has fallen silent, past the
    // meter's window, or ends before the incoming song entered, is one song's own: its own
    // stop and restart straddling the window's edge is not the transition's doing.
    let alone_from = m.end_s.max(m.outgoing_end_s) + METER_WINDOW_S;
    let mix_jump_db = jump_touching(mix, from, to, m.start_s, alone_from);
    let own_jump_db = jump(a, from - span, from).max(jump(b, to, to + span));
    let jump_db = (mix_jump_db - own_jump_db).max(0.0);
    let exit_lu = match m.exit_s {
        Some(at) => below_body(mix, body_a, at - 8.0, at),
        None => below_body(a, body_a, m.start_s - 8.0, m.start_s),
    };
    let entry_lu = below_body(b, body_b, m.end_s, m.end_s + 8.0);
    let beat = m.beat_s.max(1e-3);
    let bass_clash_beats =
        bass_clash_s(a, b, bass_a, bass_b, m.start_s, m.outgoing_end_s) / beat as f32;
    let (beat_median_ms, beat_worst_ms, beat_hits_db) = if m.synced {
        match beat_offset_ms(
            a,
            b,
            body_a,
            body_b,
            &m.a_beats_s,
            4,
            m.start_s,
            m.outgoing_end_s,
        ) {
            Some(o) if o.hits_db >= MIN_HIT_RISE_DB => {
                (Some(o.median_ms), Some(o.worst_ms), Some(o.hits_db))
            }
            Some(o) => (None, None, Some(o.hits_db)),
            None => (None, None, None),
        }
    } else {
        (None, None, None)
    };
    let downbeats_match = if m.synced {
        downbeats_match(
            &m.a_downbeats_s,
            &m.b_downbeats_s,
            beat,
            m.pivot_s,
            m.outgoing_end_s,
        )
    } else {
        None
    };
    let key_clash_s = m.keys_clash.map(|clash| {
        if clash {
            both_audible_except_s(
                a,
                b,
                (body_a, body_b),
                15.0,
                (m.start_s, m.end_s),
                &[&m.a_tonal_off, &m.b_tonal_off],
            )
        } else {
            0.0
        }
    });
    let on_phrase = match (m.exit_on_phrase, m.entry_on_phrase) {
        (Some(x), Some(e)) => Some(x && e),
        _ => None,
    };
    let window = (m.start_s, m.end_s);
    let vocal_clash_bars = match (&m.a_vocal_lines, &m.b_vocal_lines) {
        (Some(la), Some(lb)) => Some(crate::vocals::vocal_clash_bars(
            la,
            lb,
            a,
            b,
            body_a,
            body_b,
            window,
            4.0 * beat,
        )),
        _ => None,
    };
    let vocal_cut = m
        .a_vocal_lines
        .as_ref()
        .map(|la| crate::vocals::vocal_cut(la, a, body_a, window, beat, m.echoes_out));
    let impact = m
        .declares_moment
        .then(|| impact(b, body_b, bass_b, m.pivot_s, beat));
    let seam_rise_db = m.seam_rises_db.iter().copied().reduce(f32::max);

    let mut f = Failures::default();
    f.over("hole", hole_lu, gates.hole_lu, "LU", 6.0);
    let jump_gate = if m.declares_drop {
        gates.drop_jump_db
    } else {
        gates.jump_db
    };
    f.over("jump", jump_db, jump_gate, "dB", 5.0);
    f.over("exit below body", exit_lu, gates.exit_lu, "LU", 4.0);
    if !m.declares_build {
        f.over("entry below body", entry_lu, gates.entry_lu, "LU", 4.0);
    }
    f.over(
        "bass clash",
        bass_clash_beats,
        gates.bass_clash_beats,
        "beats",
        5.0,
    );
    if let (Some(md), Some(w)) = (beat_median_ms, beat_worst_ms) {
        f.over("beat offset (median)", md, gates.beat_median_ms, "ms", 2.0);
        f.over("beat offset (worst bar)", w, gates.beat_worst_ms, "ms", 1.0);
    }
    if downbeats_match == Some(false) {
        f.fail("downbeats do not line up".into(), 20.0);
    }
    if let Some(k) = key_clash_s {
        f.over("key clash", k, gates.key_clash_s, "s", 3.0);
    }
    if on_phrase == Some(false) {
        f.fail("exit or entry off the phrase".into(), 10.0);
    }
    if let Some(v) = vocal_clash_bars {
        f.over("vocal clash", v, gates.vocal_clash_bars, "bars", 10.0);
    }
    if vocal_cut == Some(true) {
        f.fail("vocal cut mid-line".into(), 10.0);
    }
    if let Some(i) = impact
        && !i.lands(gates.impact_landing_ms)
    {
        f.fail("moment does not land".into(), 10.0);
    }
    if let Some(s) = seam_rise_db {
        f.over("seam", s, gates.seam_rise_db, "dB", 5.0);
    }
    if m.max_stretch > gates.max_stretch {
        f.fail(
            format!(
                "stretch {:.1} % (gate {:.1} %)",
                m.max_stretch * 100.0,
                gates.max_stretch * 100.0
            ),
            (100.0 * (m.max_stretch - gates.max_stretch)) as f32,
        );
    }
    if m.max_pitch > gates.max_pitch {
        f.fail(format!("pitch {:.1} semitones", m.max_pitch), 10.0);
    }
    let (failures, penalty) = (f.list, f.penalty);
    Scorecard {
        hole_lu,
        jump_db,
        mix_jump_db,
        own_jump_db,
        exit_lu,
        entry_lu,
        bass_clash_beats,
        vocal_clash_bars,
        beat_median_ms,
        beat_worst_ms,
        beat_hits_db,
        downbeats_match,
        key_clash_s,
        on_phrase,
        vocal_cut,
        max_stretch: m.max_stretch,
        max_pitch: m.max_pitch,
        predicted_hole_lu: m.predicted.map(|p| p.0 as f32),
        predicted_jump_db: m.predicted.map(|p| p.1 as f32),
        predicted_bass_clash_beats: m.predicted_bass_clash_beats.map(|b| b as f32),
        impact,
        seam_rise_db,
        failures,
        score: (100.0 - penalty).clamp(0.0, 100.0),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// A curve at constant `level` from `start` for `len` seconds, with optional segments.
    fn flat(start: f64, len: f64, level: f32) -> Curves {
        let n = (len / STEP_S).round() as usize;
        Curves {
            start_s: start,
            momentary: vec![level; n],
            short_term: vec![level; n],
            bass: vec![level - 6.0; n],
            onset: Vec::new(),
        }
    }

    /// Sets the level over a span (the bass follows, 6 dB below; silence stays silent).
    fn set(c: &mut Curves, from: f64, to: f64, level: f32) {
        let r = c.range(from, to);
        for i in r {
            c.momentary[i] = level;
            c.bass[i] = if level <= FLOOR_DB {
                FLOOR_DB
            } else {
                level - 6.0
            };
        }
    }

    #[test]
    fn a_12_db_hole_reads_as_12() {
        let mut mix = flat(0.0, 60.0, -14.0);
        set(&mut mix, 30.0, 33.0, -26.0);
        let h = hole(&mix, -14.0, -14.0, 25.0, 40.0);
        assert!((h - 12.0).abs() < 0.01, "{h}");
        // A steady mix has no hole.
        assert!(hole(&flat(0.0, 60.0, -14.0), -14.0, -14.0, 25.0, 40.0).abs() < 1e-3);
    }

    #[test]
    fn a_hole_is_measured_against_the_quieter_song() {
        let mix = flat(0.0, 60.0, -18.0);
        assert!((hole(&mix, -14.0, -18.0, 10.0, 20.0)).abs() < 1e-3);
        assert!((hole(&mix, -14.0, -14.0, 10.0, 20.0) - 4.0).abs() < 1e-3);
    }

    #[test]
    fn a_slam_reads_as_its_size_and_a_slow_rise_does_not() {
        let mut mix = flat(0.0, 60.0, -30.0);
        set(&mut mix, 30.0, 60.0, -14.0);
        assert!((jump(&mix, 20.0, 40.0) - 16.0).abs() < 0.01);
        let mut ramp = flat(0.0, 60.0, -30.0);
        for (k, i) in ramp.range(20.0, 36.0).enumerate() {
            ramp.momentary[i] = -30.0 + k as f32 * 0.1;
        }
        assert!(
            jump(&ramp, 20.0, 40.0) <= 0.51,
            "{}",
            jump(&ramp, 20.0, 40.0)
        );
    }

    #[test]
    fn a_rise_after_the_outgoing_song_has_gone_is_the_incoming_songs_own() {
        // B alone restarts 1.5 s after the transition ended (a break, then its drop): inside
        // S2's window, outside the span both songs sound in.
        let mut mix = flat(0.0, 60.0, -14.0);
        set(&mut mix, 30.0, 31.5, -31.0);
        assert!((jump(&mix, 19.0, 32.0) - 17.0).abs() < 0.01);
        assert!(jump_touching(&mix, 19.0, 32.0, 20.0, 30.0 + METER_WINDOW_S) < 0.01);
        // The same slam while A still sounds counts.
        assert!((jump_touching(&mix, 19.0, 32.0, 20.0, 31.2) - 17.0).abs() < 0.01);
    }

    #[test]
    fn a_played_part_mostly_quiet_has_its_body_in_its_loud_part() {
        // 75 s of breakdown and kick outro at -28, 25 s of drop at -12: the 70th percentile
        // sits in the quiet stretches, integrated loudness gates them out (ADR 0023).
        let mut c = flat(0.0, 100.0, -28.0);
        for i in c.range(10.0, 35.0) {
            c.momentary[i] = -12.0;
            c.short_term[i] = -12.0;
        }
        assert!((quantile(&c.short_term, 0.7) + 28.0).abs() < 1e-3);
        assert!((body_level(&c) + 12.0).abs() < 1e-3);
        // Steady music keeps its 70th percentile.
        assert!((body_level(&flat(0.0, 60.0, -14.0)) + 14.0).abs() < 1e-3);
    }

    #[test]
    fn leaving_from_a_fade_out_shows_as_exit_below_body() {
        let mut a = flat(0.0, 100.0, -14.0);
        set(&mut a, 82.0, 90.0, -26.0);
        let body = body_level(&a);
        assert!((body + 14.0).abs() < 1e-3);
        assert!((below_body(&a, body, 82.0, 90.0) - 12.0).abs() < 0.01);
        assert!(below_body(&a, body, 60.0, 68.0).abs() < 0.01);
    }

    #[test]
    fn two_full_basslines_together_count_as_a_clash() {
        let a = flat(0.0, 60.0, -14.0);
        let mut b = flat(0.0, 60.0, -14.0);
        for v in &mut b.bass[..] {
            *v = FLOOR_DB;
        }
        for i in b.range(30.0, 32.0) {
            b.bass[i] = -20.0;
        }
        let s = bass_clash_s(&a, &b, -20.0, -20.0, 20.0, 40.0);
        assert!((s - 2.1).abs() < 0.11, "{s}");
    }

    #[test]
    fn beat_offsets_are_found_to_the_millisecond() {
        // Clicks every 0.5 s in A; B the same, 15 ms late.
        let len = 20.0;
        let mut a = flat(0.0, len, -14.0);
        let mut b = flat(0.0, len, -14.0);
        let n = (len / ONSET_STEP_S) as usize;
        a.onset = vec![0.0; n];
        b.onset = vec![0.0; n];
        for k in 0..40 {
            let i = (k as f64 * 0.5 / ONSET_STEP_S) as usize + 100;
            a.onset[i] = 1.0;
            b.onset[i + 15] = 1.0;
        }
        let beats: Vec<f64> = (0..40).map(|k| k as f64 * 0.5 + 0.1).collect();
        let o = beat_offset_ms(&a, &b, -14.0, -14.0, &beats, 4, 1.0, 18.0).unwrap();
        assert!((o.median_ms - 15.0).abs() < 0.01 && (o.worst_ms - 15.0).abs() < 0.01);
        assert!((o.hits_db - 10.0).abs() < 0.01);
        // Aligned: zero.
        let o = beat_offset_ms(&a, &a, -14.0, -14.0, &beats, 4, 1.0, 18.0).unwrap();
        assert_eq!(o.median_ms, 0.0);
        // Hats between the beats in B do not count: only the attack near each beat does.
        for k in 0..40 {
            let i = (k as f64 * 0.5 / ONSET_STEP_S) as usize + 100 + 250;
            b.onset[i] = 0.6;
        }
        let o = beat_offset_ms(&a, &b, -14.0, -14.0, &beats, 4, 1.0, 18.0).unwrap();
        assert!((o.median_ms - 15.0).abs() < 0.01);
        // A beat where B has two similar hits 30 ms apart is ambiguous and skipped, not
        // guessed: with every beat like that there is nothing to measure.
        for k in 0..40 {
            let i = (k as f64 * 0.5 / ONSET_STEP_S) as usize + 100;
            b.onset[i + 15 + 30] = 0.9;
        }
        assert_eq!(
            beat_offset_ms(&a, &b, -14.0, -14.0, &beats, 4, 1.0, 18.0),
            None
        );
    }

    #[test]
    fn downbeats_one_beat_apart_do_not_match() {
        let a: Vec<f64> = (0..10).map(|k| f64::from(k) * 2.0).collect();
        let ok: Vec<f64> = a.iter().map(|t| t + 0.01).collect();
        let off: Vec<f64> = a.iter().map(|t| t + 0.5).collect();
        assert_eq!(downbeats_match(&a, &ok, 0.5, 4.0, 12.0), Some(true));
        assert_eq!(downbeats_match(&a, &off, 0.5, 4.0, 12.0), Some(false));
        assert_eq!(downbeats_match(&a, &off, 0.5, 30.0, 40.0), None);
    }

    #[test]
    fn a_clean_transition_scores_100_and_a_holey_one_fails() {
        let a = flat(0.0, 120.0, -14.0);
        let b = flat(0.0, 120.0, -14.0);
        let mix = flat(0.0, 120.0, -14.0);
        let m = TransitionMeasure {
            start_s: 50.0,
            pivot_s: 55.0,
            outgoing_end_s: 60.0,
            end_s: 60.0,
            beat_s: 0.5,
            ..TransitionMeasure::default()
        };
        let mut a_solo = a.clone();
        set(&mut a_solo, 60.0, 120.0, FLOOR_DB);
        let mut b_solo = b.clone();
        set(&mut b_solo, 0.0, 50.0, FLOOR_DB);
        // A clean blend swaps the bass at the pivot: never two basslines at once.
        for i in a_solo.range(55.0, 60.0) {
            a_solo.bass[i] = FLOOR_DB;
        }
        for i in b_solo.range(50.0, 54.9) {
            b_solo.bass[i] = FLOOR_DB;
        }
        let clean = score(&m, &mix, &a_solo, &b_solo, &Gates::default());
        assert!(clean.failures.is_empty(), "{:?}", clean.failures);
        assert!(clean.score > 99.0);

        let mut holey = mix.clone();
        set(&mut holey, 52.0, 58.0, -30.0);
        let bad = score(&m, &holey, &a_solo, &b_solo, &Gates::default());
        assert!(
            bad.failures.iter().any(|f| f.starts_with("hole")),
            "{:?}",
            bad.failures
        );
        assert!(
            bad.failures.iter().any(|f| f.starts_with("jump")),
            "{:?}",
            bad.failures
        );
        assert!(bad.score < 50.0, "{}", bad.score);
    }

    /// The incoming song alone: silent until 10 s, then at -14 LUFS with its low band back at
    /// 10.3 s and one hit `late_ms` after 10 s.
    fn landing(late_ms: f64) -> Curves {
        let mut b = flat(0.0, 20.0, -14.0);
        set(&mut b, 0.0, 9.95, FLOOR_DB);
        for (i, v) in b.bass.iter_mut().enumerate() {
            *v = if i >= 103 { -20.0 } else { FLOOR_DB };
        }
        b.onset = vec![0.0; 20_000];
        // The envelope peaks `ONSET_WINDOW_STEPS - 1` steps after the hit starts.
        let k = ((10.0 + late_ms / 1e3) / ONSET_STEP_S).round() as usize
            + crate::meter::ONSET_WINDOW_STEPS
            - 1;
        b.onset[k] = 1.0;
        b
    }

    #[test]
    fn a_moment_that_lands_on_time_passes_and_a_late_one_does_not() {
        let i = impact(&landing(10.0), -14.0, -20.0, 10.0, 0.5);
        assert!((i.landing_ms.unwrap() - 10.0).abs() < 0.5, "{i:?}");
        assert!(i.first_bar_below_body_lu.abs() < 0.01, "{i:?}");
        assert!((i.bass_back_beats.unwrap() - 0.6).abs() < 0.01, "{i:?}");
        assert!(i.lands(25.0));
        let late = impact(&landing(30.0), -14.0, -20.0, 10.0, 0.5);
        assert!((late.landing_ms.unwrap() - 30.0).abs() < 0.5, "{late:?}");
        assert!(!late.lands(25.0));
        // Arriving 6 dB under its body fails too.
        let soft = impact(&landing(10.0), -8.0, -20.0, 10.0, 0.5);
        assert!((soft.first_bar_below_body_lu - 6.0).abs() < 0.01);
        assert!(!soft.lands(25.0));
    }

    #[test]
    fn a_click_at_a_seam_reads_as_its_size() {
        let sr = 48_000;
        let at = 24_000;
        let steady = vec![0.1f32; 48_000];
        assert!(seam_rise_db(&steady, sr, at).unwrap().abs() < 1e-3);
        // Four times the amplitude over the 5 ms around the seam: 16 times the energy.
        let mut click = steady.clone();
        for v in &mut click[at - 120..at + 120] {
            *v = 0.4;
        }
        let r = seam_rise_db(&click, sr, at).unwrap();
        assert!((r - 12.04).abs() < 0.01, "{r}");
        assert_eq!(seam_rise_db(&steady, sr, 100), None);
    }
}

//! The mashup map (TX-07, ADR 0035): whose vocal fits over whose instrumental, and where.
//!
//! For an ordered pair, the vocal's song V and the instrumental's song I, both with stems:
//!
//! 1. **Tempo.** I's tempo over V's, folded at 2:1, within `max_stretch` (the scorecard's
//!    S12): the vocal is never stretched more.
//! 2. **Notes.** Over every passage of V that starts on a phrase and is mostly sung, against
//!    every passage of I that starts on a phrase and is at body level, at every shift of I
//!    within `max_shift_semitones`: the mean, over V's sung beats, of the correlation (the
//!    cosine of the notes less their mean over the pitch classes) between V's
//!    vocal notes and I's shifted bass-and-music notes on the beat that plays with it. The
//!    vocal keeps its key; the instrumental is what moves.
//! 3. **Shape.** I's own vocal, muted by its stem, still bleeds: the share of its passage on
//!    which it sings costs `bleed_cost`; so does a shift and a stretch beyond the preferred.
//! 4. **Role.** The vocal's song leaves (its passage late in it, the instrumental's early) or
//!    arrives (the other way round; then no shift, since the outgoing song is never re-pitched
//!    while it plays). The best passage per role is kept if it scores `min_score` or more.
//!
//! Pure: features in, entries out. The work per pair is bounded by `max_starts`.

use dj_core::config::{Config, MashupConfig};
use dj_core::ids::TrackId;
use dj_core::mashup::MashupFit;
use dj_core::stems::{Stem, StemLayer, beats_digest};

use crate::track::{Entry, PlanTrack, Prepared};

/// A beat counts as sung when the vocal sounds over at least this share of it.
const SUNG_BEAT: f32 = 0.5;

/// What the map needs of one song: its grid, phrases and notes per beat, from its analysis
/// and its stems layer.
#[derive(Clone, Debug)]
pub struct MashupSide {
    id: TrackId,
    bpm: f64,
    beats_per_bar: u8,
    /// Phrase starts: `(beat index of the downbeat, time)`, in order.
    phrases: Vec<(i32, usize, f64)>,
    /// Audible span, seconds.
    span: (f64, f64),
    beat_s: Vec<f64>,
    /// Unit-length vocal notes per beat (zero where none).
    vocal: Vec<[f32; 12]>,
    /// Unit-length bass-and-music notes per beat (zero where none).
    music: Vec<[f32; 12]>,
    /// The vocal's sounding share per beat.
    sung: Vec<f32>,
    /// The mix's loudness per beat and its body level, LUFS.
    loud: Vec<f32>,
    body: f32,
}

/// `n` less its mean over the twelve pitch classes, scaled to unit length (zero where flat):
/// what a beat's notes say beyond a level spread over every pitch class (noise, a diffuse
/// mix), so two diffuse beats do not look alike.
fn unit(n: &[u8; 12]) -> [f32; 12] {
    let v = n.map(f32::from);
    let mean = v.iter().sum::<f32>() / 12.0;
    let v = v.map(|x| x - mean);
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm <= 1e-6 {
        [0.0; 12]
    } else {
        v.map(|x| x / norm)
    }
}

impl MashupSide {
    /// What the side read from the song's analysis, as text (for the digest).
    fn key(&self) -> String {
        format!(
            "{:.4}|{}|{:?}|{:.3?}|{:.2}|{}",
            self.bpm,
            self.beats_per_bar,
            self.phrases,
            self.span,
            self.body,
            self.loud
                .iter()
                .map(|x| (x * 10.0).round() as i32)
                .sum::<i32>()
        )
    }

    /// The side of `track` with its stems layer, or `None` when either lacks what the map
    /// needs: a grid, a mix map, and a layer of the current version measured on that grid.
    pub fn new(track: &PlanTrack, layer: &StemLayer, config: &Config) -> Option<Self> {
        let entry = Entry::new(
            track.clone(),
            &config.planner.confidence,
            &config.engine.gain,
        );
        let prepared = Prepared::new(
            &entry,
            track.load(),
            &config.engine,
            config.planner.transitions.phrase_bars,
        );
        let analysis = prepared.analysis()?;
        let grid = analysis.grid.as_ref()?;
        let map = analysis.mix_map.as_ref()?;
        let beat_s: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
        let n = beat_s.len();
        if layer.beats != beats_digest(&beat_s)
            || layer.vocal_notes.len() != n
            || layer.music_notes.len() != n
            || map.beat_lufs.len() != n
        {
            return None;
        }
        let sung = layer.share(Stem::Vocals)?.to_vec();
        if sung.len() != n {
            return None;
        }
        let phrases = prepared
            .phrase_starts
            .iter()
            .filter_map(|&bar| {
                let i = prepared.downbeat_index(bar)?;
                Some((bar, i, beat_s[i]))
            })
            .collect();
        Some(Self {
            id: track.id,
            bpm: grid.tempo.bpm,
            beats_per_bar: grid.beats_per_bar.max(1),
            phrases,
            span: prepared.audible(),
            vocal: layer.vocal_notes.iter().map(unit).collect(),
            music: layer.music_notes.iter().map(unit).collect(),
            sung,
            loud: map.beat_lufs.clone(),
            body: map.body_lufs,
            beat_s,
        })
    }

    /// The song.
    pub fn id(&self) -> TrackId {
        self.id
    }

    /// Phrase starts whose time is in `lo..=hi`, at most `max` of them, evenly spread.
    fn starts(&self, lo: f64, hi: f64, max: usize) -> Vec<(i32, usize)> {
        let all: Vec<(i32, usize)> = self
            .phrases
            .iter()
            .filter(|(_, _, t)| *t >= lo - 1e-6 && *t <= hi + 1e-6)
            .map(|&(bar, i, _)| (bar, i))
            .collect();
        if all.len() <= max {
            return all;
        }
        (0..max)
            .map(|k| all[k * (all.len() - 1) / (max - 1).max(1)])
            .collect()
    }

    /// The time `beats` after beat `i` starts (extrapolated past the grid).
    fn time_after(&self, i: usize, beats: usize) -> f64 {
        let j = i + beats;
        match self.beat_s.get(j) {
            Some(t) => *t,
            None => {
                let last = self.beat_s.len().saturating_sub(1);
                let period = 60.0 / self.bpm.max(1.0);
                self.beat_s.get(last).copied().unwrap_or(0.0) + (j - last) as f64 * period
            }
        }
    }
}

/// The instrumental's beats per vocal beat and the stretch, folded at 2:1, or `None` beyond
/// `max_stretch`.
fn fold(v_bpm: f64, i_bpm: f64, max_stretch: f64) -> Option<(f64, f64)> {
    [1.0, 2.0, 0.5]
        .into_iter()
        .map(|ratio| (ratio, i_bpm / (ratio * v_bpm) - 1.0))
        .filter(|(_, s)| s.abs() <= max_stretch + 1e-9)
        .min_by(|x, y| x.1.abs().total_cmp(&y.1.abs()))
}

/// The best passage of `v`'s vocal over `i`'s instrumental in each role (TX-07), those that
/// score `min_score` or more.
pub fn fits(v: &MashupSide, i: &MashupSide, cfg: &MashupConfig) -> Vec<MashupFit> {
    if v.id == i.id || v.beats_per_bar != i.beats_per_bar || !cfg.enabled {
        return Vec::new();
    }
    let Some((ratio, stretch)) = fold(v.bpm, i.bpm, cfg.max_stretch) else {
        return Vec::new();
    };
    let stretch_cost = if stretch.abs() > cfg.preferred_stretch {
        cfg.stretch_score_cost * (stretch.abs() - cfg.preferred_stretch)
            / (cfg.max_stretch - cfg.preferred_stretch).max(1e-9)
    } else {
        0.0
    };
    let bpb = usize::from(v.beats_per_bar);
    let max_starts = cfg.max_starts as usize;
    let at = |s: &MashupSide, share: f64| s.span.0 + share * (s.span.1 - s.span.0);
    let mut out = Vec::new();
    for leaves in [true, false] {
        // The outgoing song's passage late in it, the incoming's early.
        let (v_lo, v_hi, i_lo, i_hi) = if leaves {
            (
                at(v, cfg.outgoing_from_fraction),
                v.span.1,
                i.span.0,
                at(i, cfg.incoming_until_fraction),
            )
        } else {
            (
                v.span.0,
                at(v, cfg.incoming_until_fraction),
                at(i, cfg.outgoing_from_fraction),
                i.span.1,
            )
        };
        let v_starts = v.starts(v_lo, v_hi, max_starts);
        let i_starts = i.starts(i_lo, i_hi, max_starts);
        let shifts: Vec<i8> = if leaves {
            let m = i8::try_from(cfg.max_shift_semitones).unwrap_or(0);
            (-m..=m).collect()
        } else {
            vec![0]
        };
        let mut best: Option<MashupFit> = None;
        for &bars in &cfg.passage_bars {
            let vb = bars as usize * bpb;
            let ib = (vb as f64 * ratio).round() as usize;
            for &(v_bar, vs) in &v_starts {
                if vs + vb > v.beat_s.len() || v.time_after(vs, vb) > v.span.1 {
                    continue;
                }
                let sung: Vec<usize> = (0..vb)
                    .filter(|&j| v.sung[vs + j] >= SUNG_BEAT)
                    .filter(|&j| v.vocal[vs + j].iter().any(|x| *x > 0.0))
                    .collect();
                if (sung.len() as f64) < cfg.sung_share * vb as f64 {
                    continue;
                }
                // The incoming song must have enough left after the passage.
                if !leaves && v.span.1 - v.time_after(vs, vb) < cfg.incoming_remaining_s {
                    continue;
                }
                for &(i_bar, is) in &i_starts {
                    if is + ib > i.beat_s.len() || i.time_after(is, ib) > i.span.1 {
                        continue;
                    }
                    if leaves && i.span.1 - i.time_after(is, ib) < cfg.incoming_remaining_s {
                        continue;
                    }
                    let loud = i.loud[is..is + ib]
                        .iter()
                        .map(|x| f64::from(*x))
                        .sum::<f64>()
                        / ib.max(1) as f64;
                    if loud < f64::from(i.body) - cfg.body_tolerance_lu {
                        continue;
                    }
                    let bleed = i.sung[is..is + ib]
                        .iter()
                        .filter(|s| **s >= SUNG_BEAT)
                        .count() as f64
                        / ib.max(1) as f64;
                    // I's notes on the beats that play with each sung beat of V.
                    let music: Vec<[f32; 12]> = sung
                        .iter()
                        .map(|&j| {
                            let k0 = is + (j as f64 * ratio).floor() as usize;
                            let k1 = (is + ((j + 1) as f64 * ratio).floor() as usize).max(k0 + 1);
                            let mut m = [0f32; 12];
                            for row in &i.music[k0.min(i.music.len())..k1.min(i.music.len())] {
                                for (a, b) in m.iter_mut().zip(row) {
                                    *a += b;
                                }
                            }
                            m
                        })
                        .collect();
                    for &shift in &shifts {
                        let mut sum = 0f64;
                        for (&j, m) in sung.iter().zip(&music) {
                            let vn = &v.vocal[vs + j];
                            // The music's notes less their mean (the vocal's are centred, so
                            // the dot product needs only the centred norm).
                            let mean = m.iter().sum::<f32>() / 12.0;
                            let norm = m
                                .iter()
                                .map(|x| (x - mean) * (x - mean))
                                .sum::<f32>()
                                .sqrt();
                            if norm <= 1e-6 {
                                continue;
                            }
                            // I shifted up by `shift`: its pitch class `pc` sounds as
                            // `pc + shift`.
                            let mut dot = 0f32;
                            for (pc, x) in vn.iter().enumerate() {
                                let from = (pc as i32 - i32::from(shift)).rem_euclid(12) as usize;
                                dot += x * m[from];
                            }
                            sum += f64::from(dot / norm);
                        }
                        let score = sum / sung.len().max(1) as f64
                            - cfg.bleed_cost * bleed
                            - cfg.shift_score_cost * f64::from(shift.unsigned_abs())
                            - stretch_cost;
                        let fit = MashupFit {
                            vocal: v.id,
                            music: i.id,
                            vocal_leaves: leaves,
                            vocal_bar: v_bar,
                            music_bar: i_bar,
                            bars,
                            shift,
                            beats_ratio: ratio,
                            stretch,
                            score: score as f32,
                        };
                        if best.as_ref().is_none_or(|b| fit.score > b.score + 1e-6) {
                            best = Some(fit);
                        }
                    }
                }
            }
        }
        if let Some(b) = best
            && f64::from(b.score) >= cfg.min_score
        {
            out.push(b);
        }
    }
    out
}

/// Every entry of the map among `sides` (each ordered pair, both roles), in a fixed order.
pub fn map(sides: &[MashupSide], cfg: &MashupConfig) -> Vec<MashupFit> {
    let mut out = Vec::new();
    for v in sides {
        for i in sides {
            out.extend(fits(v, i, cfg));
        }
    }
    out.sort_by(|x, y| (x.vocal, x.music, x.vocal_leaves).cmp(&(y.vocal, y.music, y.vocal_leaves)));
    out
}

/// A digest of what an entry of the pair (`v`, `i`) depends on besides the two songs' ids:
/// the map's version and configuration, each song's stems layer (separator, version, grid) and
/// what the side read from its analysis (tempo, phrases, levels). A stored entry with another
/// digest is computed again.
pub fn inputs_digest(
    (v, v_layer): (&MashupSide, &StemLayer),
    (i, i_layer): (&MashupSide, &StemLayer),
    cfg: &MashupConfig,
) -> String {
    let text = format!(
        "{}|{cfg:?}|{}|{}|{}|{}|{}|{}|{}",
        dj_core::mashup::MASHUP_MAP_VERSION,
        v_layer.separator,
        v_layer.version,
        v_layer.beats,
        i_layer.version,
        i_layer.beats,
        v.key(),
        i.key(),
    );
    dj_core::ids::Digest::of_bytes(text.as_bytes()).to_string()
}

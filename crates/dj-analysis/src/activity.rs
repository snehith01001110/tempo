//! Activity sources (AN-03): per beat, how active each of vocals, drums, bass and other is
//! (0 to 1), with the source's id and grade, and the vocal lines that follow from it.
//!
//! Sources: the stored stems (the stems layer, ST-04: each stem's level against its own body
//! level); Apple's analysis (ST-06: the framework's activity frames read per beat); our own
//! harmonic-percussive split of the
//! mix (drums and the low band only, never vocals). A source that does not know a stem leaves
//! it out: vocal fields are then unknown, never guessed.

use dj_core::analysis::{MixMap, PointVocal, TrackAnalysis};
use dj_core::config::ActivityConfig;
use dj_core::stems::{Activity, ActivityFrames, SeparatorGrade, Stem, StemLayer, VocalLine};

/// The id of our own split's source (source 3).
pub const OWN_SPLIT_SOURCE: &str = "mix:low-band:1";

/// Activity from the stems layer: a beat at its stem's body level, or no more than
/// `full_below_body_db` under it, is fully active; `silent_below_body_db` under it, or below
/// `floor_lufs`, is silent; linear in between. The source id is `stems:<separator id>`.
pub fn from_stem_layer(
    layer: &StemLayer,
    grade: SeparatorGrade,
    beats: &[f64],
    cfg: &ActivityConfig,
) -> Activity {
    let stems = layer
        .beat_lufs
        .iter()
        .map(|(stem, levels)| {
            let body = layer.body(*stem).unwrap_or(cfg.floor_lufs);
            let values = levels
                .iter()
                .map(|&l| level_activity(l, body, cfg))
                .collect();
            (*stem, values)
        })
        .collect();
    let mut a = Activity {
        source: format!("stems:{}", layer.separator),
        grade,
        stems,
        vocal_lines: None,
    };
    // Lines follow where the voice sounds, not its mean level: a held note's release keeps a
    // breath's mean level up.
    a.vocal_lines = layer
        .share(Stem::Vocals)
        .map(|v| vocal_lines(v, beats, cfg));
    a
}

/// Activity from a system analysis (ST-06, source 2): each beat's mean of the frames that
/// start inside it (the nearest frame when none does), for every stem the framework reports.
/// Vocal lines are runs of beats whose vocal activity reaches `line_on`, as for the stems.
/// The source id is the frames' source and OS build; the grade is `analysis` (no audio).
pub fn from_frames(frames: &ActivityFrames, beats: &[f64], cfg: &ActivityConfig) -> Activity {
    let spans = beat_spans(beats);
    let hop = frames.hop_s.max(1e-3);
    let stems: Vec<(Stem, Vec<f32>)> = Stem::ALL
        .iter()
        .filter_map(|&stem| {
            let f = frames.frames(stem)?;
            let values = spans
                .iter()
                .map(|&(a, b)| {
                    if f.is_empty() {
                        return 0.0;
                    }
                    let first = ((a / hop).ceil().max(0.0) as usize).min(f.len());
                    let end = ((b / hop).ceil().max(0.0) as usize).min(f.len());
                    let sum: u32 = f[first..end.max(first)].iter().map(|&v| u32::from(v)).sum();
                    let n = end.saturating_sub(first);
                    let v = if n > 0 {
                        sum as f32 / n as f32
                    } else {
                        let near = ((a / hop).round().max(0.0) as usize).min(f.len() - 1);
                        f32::from(f[near])
                    };
                    v / 255.0
                })
                .collect();
            Some((stem, values))
        })
        .collect();
    // Lines from the voice's activity per beat, read like a vocal stem's sounding share:
    // on the real set this put line edges nearer the vocal stem's than the framework's
    // detected spans did (ST-06).
    let vocal_lines = stems
        .iter()
        .find(|(s, _)| *s == Stem::Vocals)
        .map(|(_, v)| vocal_lines(v, beats, cfg));
    Activity {
        source: format!("{}@{}", frames.source, frames.os_build),
        grade: SeparatorGrade::Analysis,
        stems,
        vocal_lines,
    }
}

/// Each beat's span (start, end, seconds): to the next beat, the last one as long as the one
/// before it.
fn beat_spans(beats: &[f64]) -> Vec<(f64, f64)> {
    (0..beats.len())
        .map(|i| {
            let end = match beats.get(i + 1) {
                Some(&e) => e,
                None if i > 0 => beats[i] + (beats[i] - beats[i - 1]),
                None => beats[i] + 0.5,
            };
            (beats[i], end)
        })
        .collect()
}

/// Our own split (source 3), from the mix map the beat analysis already made: the low band's
/// level per beat against its body gives the bass. It knows no vocals (and, until the
/// percussive part is kept per beat, no drums): those stay unknown.
pub fn from_mix_map(map: &MixMap, cfg: &ActivityConfig) -> Activity {
    let low: Vec<f32> = map.beat_band_lufs.iter().map(|b| b[0]).collect();
    let mut sorted = low.clone();
    sorted.sort_by(f32::total_cmp);
    let body = sorted
        .get(((sorted.len().saturating_sub(1)) as f64 * 0.9).round() as usize)
        .copied()
        .unwrap_or(cfg.floor_lufs);
    Activity {
        source: OWN_SPLIT_SOURCE.to_owned(),
        grade: SeparatorGrade::Analysis,
        stems: vec![(
            Stem::Bass,
            low.iter().map(|&l| level_activity(l, body, cfg)).collect(),
        )],
        vocal_lines: None,
    }
}

/// Fills what `activity` knows into a track's analysis: each section's `vocal_activity` (its
/// beats' mean vocal activity) and `has_beat` (its mean drums activity reaches
/// `section_beat_on`), the character's vocal share (AN-06), and each mix point's
/// [`PointVocal`]. What the source does not know is
/// left as the beat analysis made it.
pub fn apply(analysis: &mut TrackAnalysis, activity: &Activity, cfg: &ActivityConfig) {
    let Some(grid) = &analysis.grid else {
        return;
    };
    let beats: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
    let span = |a: f64, b: f64| {
        (
            beats.partition_point(|t| *t < a),
            beats.partition_point(|t| *t < b),
        )
    };
    let mean = |v: &[f32], (a, b): (usize, usize)| {
        let v = v.get(a..b.min(v.len())).unwrap_or_default();
        (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
    };
    for s in &mut analysis.sections {
        let range = span(s.start_s, s.end_s);
        if let Some(v) = activity.stem(Stem::Vocals).and_then(|v| mean(v, range)) {
            s.vocal_activity = Some(v);
        }
        if let Some(d) = activity.stem(Stem::Drums).and_then(|v| mean(v, range)) {
            s.has_beat = d >= cfg.section_beat_on;
        }
    }
    // The vocals known, the character's vocal share follows the sections' (AN-06).
    if activity.stem(Stem::Vocals).is_some() {
        let share = crate::character::vocal_share(analysis);
        if let Some(c) = &mut analysis.character {
            c.vocal_share = share;
        }
    }
    let (Some(lines), Some(map)) = (&activity.vocal_lines, &mut analysis.mix_map) else {
        return;
    };
    for p in &mut map.points {
        let at = beats.partition_point(|t| *t < p.time_s - 0.05) as u32;
        let inside_line = lines.iter().any(|l| l.start_beat <= at && at < l.end_beat);
        let just_ended = lines
            .iter()
            .any(|l| l.end_beat <= at && at - l.end_beat <= cfg.just_ended_beats);
        let starts_within_beats = lines
            .iter()
            .filter(|l| l.start_beat >= at)
            .map(|l| l.start_beat - at)
            .find(|d| *d <= cfg.starts_within_beats);
        p.vocal = Some(PointVocal {
            just_ended,
            starts_within_beats,
            inside_line,
        });
    }
}

/// One beat's activity from its level and its stem's body level.
fn level_activity(level: f32, body: f32, cfg: &ActivityConfig) -> f32 {
    if level <= cfg.floor_lufs || body <= cfg.floor_lufs {
        return 0.0;
    }
    let below = body - level;
    let span = (cfg.silent_below_body_db - cfg.full_below_body_db).max(1e-3);
    (1.0 - (below - cfg.full_below_body_db) / span).clamp(0.0, 1.0)
}

/// Vocal lines: runs of beats whose sounding share of the vocal stem reaches `line_on`, of at least
/// `line_min_beats` beats, snapped to the beats (a line ends where its last beat ends).
pub fn vocal_lines(vocals: &[f32], beats: &[f64], cfg: &ActivityConfig) -> Vec<VocalLine> {
    let n = vocals.len().min(beats.len());
    let end_of = |i: usize| -> f64 {
        match beats.get(i + 1) {
            Some(&e) => e,
            None if i > 0 => beats[i] + (beats[i] - beats[i - 1]),
            None => beats[i] + 0.5,
        }
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if vocals[i] < cfg.line_on {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && vocals[i] >= cfg.line_on {
            i += 1;
        }
        if (i - start) as u32 >= cfg.line_min_beats {
            out.push(VocalLine {
                start_beat: start as u32,
                end_beat: i as u32,
                start_s: beats[start],
                end_s: end_of(i - 1),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_read_per_beat_and_ranges_give_lines() {
        let cfg = ActivityConfig::default();
        // Beats every half second; frames every 50 ms, ten to a beat.
        let beats: Vec<f64> = (0..8).map(|i| 0.5 * f64::from(i)).collect();
        let mut vocal = vec![0u8; 80];
        vocal[10..40].fill(255);
        let frames = ActivityFrames {
            source: "sys:1".to_owned(),
            os_build: "26A434".to_owned(),
            hop_s: 0.05,
            frames: vec![(Stem::Drums, vec![51; 80]), (Stem::Vocals, vocal)],
            ranges: vec![(Stem::Vocals, vec![(0.5, 2.0), (3.0, 3.2)])],
        };
        let a = from_frames(&frames, &beats, &cfg);
        assert_eq!(a.source, "sys:1@26A434");
        assert_eq!(a.grade, SeparatorGrade::Analysis);
        let v = a.stem(Stem::Vocals).unwrap();
        assert_eq!(v.len(), 8);
        assert_eq!(&v[..5], &[0.0, 1.0, 1.0, 1.0, 0.0]);
        assert!((a.stem(Stem::Drums).unwrap()[3] - 0.2).abs() < 1e-6);
        assert_eq!(a.stem(Stem::Bass), None, "a stem not reported is unknown");
        // One line over beats 1 to 3: the ranges are kept, the lines follow the activity.
        let lines = a.vocal_lines.unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!((lines[0].start_beat, lines[0].end_beat), (1, 4));
        // The voice reported silent: no line. Not reported at all: unknown.
        let silent = ActivityFrames {
            frames: vec![(Stem::Vocals, vec![0; 80])],
            ..frames.clone()
        };
        assert_eq!(from_frames(&silent, &beats, &cfg).vocal_lines, Some(vec![]));
        let unknown = ActivityFrames {
            frames: vec![(Stem::Drums, vec![51; 80])],
            ..frames
        };
        assert_eq!(from_frames(&unknown, &beats, &cfg).vocal_lines, None);
    }

    #[test]
    fn levels_map_to_activity_and_runs_to_lines() {
        let cfg = ActivityConfig::default();
        let beats: Vec<f64> = (0..12).map(|i| 0.5 * f64::from(i)).collect();
        // Silent, then four sung beats, one rest, then three more, a lone beat, silence.
        let v = [
            -70.0, -70.0, -20.0, -21.0, -20.0, -22.0, -60.0, -20.0, -20.0, -20.0, -70.0, -20.0,
        ];
        let layer = StemLayer {
            separator: "sep:1".to_owned(),
            version: dj_core::stems::STEM_LAYER_VERSION,
            beats: dj_core::stems::beats_digest(&beats),
            beat_lufs: vec![(Stem::Vocals, v.to_vec())],
            body_lufs: vec![(Stem::Vocals, -20.0)],
            beat_share: vec![(
                Stem::Vocals,
                v.iter()
                    .map(|l| if *l > -30.0 { 0.9 } else { 0.0 })
                    .collect(),
            )],
            vocal_notes: Vec::new(),
            music_notes: Vec::new(),
        };
        let a = from_stem_layer(&layer, SeparatorGrade::Playback, &beats, &cfg);
        assert_eq!(a.source, "stems:sep:1");
        let act = a.stem(Stem::Vocals).unwrap();
        assert_eq!(act[0], 0.0);
        assert_eq!(act[2], 1.0);
        assert_eq!(act[6], 0.0);
        assert_eq!(
            a.stem(Stem::Drums),
            None,
            "a stem the source lacks is unknown"
        );
        let lines = a.vocal_lines.unwrap();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!((lines[0].start_beat, lines[0].end_beat), (2, 6));
        assert_eq!((lines[0].start_s, lines[0].end_s), (1.0, 3.0));
        assert_eq!((lines[1].start_beat, lines[1].end_beat), (7, 10));
    }
}

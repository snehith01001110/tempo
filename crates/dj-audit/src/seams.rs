//! S17 (ADR 0022, ADR 0025): the mix around every seam of a timeline, kept while it renders.
//!
//! A seam is a jump inside a clip (a loop's wrap, a roll). The engine plays it as a crossfade
//! that ends on the jump, so the beat jumped to lands whole; the seam is measured at the
//! middle of that crossfade, where a badly matched jump would show, with
//! [`seam_rise_db`](crate::metrics::seam_rise_db).

use dj_core::timeline::Timeline;

use crate::metrics::seam_rise_db;

/// The 5 ms around a seam and the 50 ms before it: what [`seam_rise_db`] reads.
const HALF_S: f64 = 0.0025;
const BEFORE_S: f64 = 0.05;

struct Tap {
    clip: usize,
    /// Output sample S17 is measured at.
    at: u64,
    /// First output sample kept.
    from: u64,
    /// Mono mix from `from`.
    samples: Vec<f32>,
}

/// The rendered mix around each seam of the chosen clips.
pub struct SeamTaps {
    sample_rate_hz: u32,
    taps: Vec<Tap>,
    len: usize,
}

impl SeamTaps {
    /// Taps for every jump of `clips` (indices into `timeline.clips`; `None` for all), with the
    /// engine's jump crossfade of `crossfade_ms`.
    pub fn new(timeline: &Timeline, crossfade_ms: f64, clips: Option<&[usize]>) -> Self {
        let sr = f64::from(timeline.sample_rate_hz);
        let half = (HALF_S * sr).round() as u64;
        let before = (BEFORE_S * sr).round() as u64;
        let mut taps = Vec::new();
        for (k, clip) in timeline.clips.iter().enumerate() {
            if clips.is_some_and(|c| !c.contains(&k)) {
                continue;
            }
            for j in clip.warp.jumps() {
                let t = j.output_sample;
                let ratio = clip.warp.ratio_at(t.saturating_sub(1)).unwrap_or(1.0);
                let at = t.saturating_sub((crossfade_ms / 1e3 * sr / 2.0 / ratio).round() as u64);
                taps.push(Tap {
                    clip: k,
                    at,
                    from: at.saturating_sub(half + before),
                    samples: Vec::new(),
                });
            }
        }
        Self {
            sample_rate_hz: timeline.sample_rate_hz,
            taps,
            len: (2 * half + before) as usize,
        }
    }

    /// Whether there is any seam to measure.
    pub fn is_empty(&self) -> bool {
        self.taps.is_empty()
    }

    /// Takes rendered frames starting at output sample `position`.
    pub fn push(&mut self, position: u64, left: &[f32], right: &[f32]) {
        let end = position + left.len() as u64;
        for tap in &mut self.taps {
            let want = tap.from + self.len as u64;
            if end <= tap.from || position >= want {
                continue;
            }
            let lo = tap.from.max(position);
            let hi = want.min(end);
            for t in lo..hi {
                let i = (t - position) as usize;
                if tap.samples.len() == (t - tap.from) as usize {
                    tap.samples.push(0.5 * (left[i] + right[i]));
                }
            }
        }
    }

    /// S17 at each seam of `clips` between output seconds `from_s` and `to_s`, dB.
    pub fn rises(&self, clips: &[usize], from_s: f64, to_s: f64) -> Vec<f32> {
        let sr = f64::from(self.sample_rate_hz);
        self.taps
            .iter()
            .filter(|t| clips.contains(&t.clip))
            .filter(|t| {
                let s = t.at as f64 / sr;
                from_s <= s && s <= to_s
            })
            .filter_map(|t| seam_rise_db(&t.samples, self.sample_rate_hz, (t.at - t.from) as usize))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use dj_core::ids::{Digest, TrackId};
    use dj_core::timeline::{
        Clip, DeckLanes, MasterLanes, MediaRef, TIMELINE_SCHEMA_VERSION, WarpAnchor, WarpMap,
    };

    #[test]
    fn a_tap_reads_the_seam_in_the_middle_of_its_crossfade() {
        let sr = 48_000u32;
        let timeline = Timeline {
            schema_version: TIMELINE_SCHEMA_VERSION,
            sample_rate_hz: sr,
            revision: 1,
            start_sample: 0,
            clips: vec![Clip {
                deck: 0,
                media: MediaRef {
                    track_id: TrackId(Digest::of_bytes(b"x")),
                    path: None,
                },
                trim_db: 0.0,
                warp: WarpMap {
                    anchors: vec![
                        WarpAnchor::new(0, 0.0),
                        WarpAnchor::jump(48_000, 48_000.0, 0.0),
                        WarpAnchor::new(96_000, 48_000.0),
                    ],
                },
                lanes: DeckLanes::default(),
                sources: None,
            }],
            master: MasterLanes::default(),
        };
        let mut taps = SeamTaps::new(&timeline, 8.0, None);
        // Steady, then four times the amplitude from 4 ms before the jump: a 12 dB step that
        // the 5 ms around the crossfade's middle (4 ms before the jump) half covers.
        let mut x = vec![0.1f32; 96_000];
        for v in &mut x[48_000 - 192..] {
            *v = 0.4;
        }
        for chunk in (0..96_000).step_by(128) {
            taps.push(chunk as u64, &x[chunk..chunk + 128], &x[chunk..chunk + 128]);
        }
        let rises = taps.rises(&[0], 0.0, 2.0);
        assert_eq!(rises.len(), 1);
        let want = 10.0 * ((0.5 * 0.01 + 0.5 * 0.16) / 0.01f32).log10();
        assert!((rises[0] - want).abs() < 0.1, "{rises:?} against {want}");
        assert!(taps.rises(&[0], 1.5, 2.0).is_empty());
        assert!(taps.rises(&[1], 0.0, 2.0).is_empty());
    }
}

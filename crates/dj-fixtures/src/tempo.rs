//! Beat times from a tempo map.

use crate::spec::{FixtureSpec, TempoMap};

/// The exact time of every beat of a fixture.
#[derive(Clone, Debug)]
pub(crate) struct BeatClock {
    /// Start time of beat `i`; the final entry is the end of the last bar.
    times_s: Vec<f64>,
    pickup_beats: u32,
    beats_per_bar: u32,
}

impl BeatClock {
    pub(crate) fn new(spec: &FixtureSpec) -> Self {
        let beats_per_bar = u32::from(spec.beats_per_bar);
        let pickup_beats = u32::from(spec.pickup_beats);
        let bars: u32 = spec.sections.iter().map(|s| s.bars).sum();
        let total_beats = pickup_beats + bars * beats_per_bar;
        let mut times_s = Vec::with_capacity(total_beats as usize + 1);
        let mut t = spec.lead_silence_s;
        for b in 0..=total_beats {
            times_s.push(t);
            let position_bars = (f64::from(b) - f64::from(pickup_beats)) / f64::from(beats_per_bar);
            t += 60.0 / bpm_at(&spec.tempo, position_bars);
        }
        Self {
            times_s,
            pickup_beats,
            beats_per_bar,
        }
    }

    /// Number of beats (excluding the end marker).
    pub(crate) fn beats(&self) -> usize {
        self.times_s.len() - 1
    }

    /// Start time of beat `index`.
    pub(crate) fn beat_time(&self, index: usize) -> f64 {
        self.times_s[index.min(self.times_s.len() - 1)]
    }

    /// End of the last bar.
    pub(crate) fn end_s(&self) -> f64 {
        self.times_s[self.times_s.len() - 1]
    }

    /// Duration of beat `index`.
    pub(crate) fn beat_duration(&self, index: usize) -> f64 {
        let i = index.min(self.times_s.len() - 2);
        self.times_s[i + 1] - self.times_s[i]
    }

    /// Time at a fractional beat position (linear within a beat).
    pub(crate) fn time_at(&self, beat_position: f64) -> f64 {
        let index = beat_position.floor().max(0.0) as usize;
        let frac = beat_position - index as f64;
        self.beat_time(index) + frac * self.beat_duration(index)
    }

    /// Global beat index of beat 1 of `bar` (1-based).
    pub(crate) fn bar_start_index(&self, bar: u32) -> usize {
        (self.pickup_beats + (bar - 1) * self.beats_per_bar) as usize
    }

    /// `(bar, beat_in_bar)` of a global beat index. Pickup beats are in bar 0.
    pub(crate) fn bar_and_beat(&self, index: usize) -> (i32, u8) {
        let index = index as u32;
        if index < self.pickup_beats {
            let beat = self.beats_per_bar - self.pickup_beats + index + 1;
            (0, beat as u8)
        } else {
            let k = index - self.pickup_beats;
            (
                (k / self.beats_per_bar + 1) as i32,
                (k % self.beats_per_bar + 1) as u8,
            )
        }
    }
}

/// Instantaneous tempo at a position measured in bars from the start of bar 1.
pub(crate) fn bpm_at(map: &TempoMap, position_bars: f64) -> f64 {
    let mut bpm = map.start_bpm;
    for change in &map.changes {
        let start = f64::from(change.at_bar) - 1.0;
        let len = f64::from(change.over_bars);
        if position_bars < start {
            break;
        }
        if len > 0.0 && position_bars < start + len {
            let x = (position_bars - start) / len;
            bpm += (change.to_bpm - bpm) * x;
            break;
        }
        bpm = change.to_bpm;
    }
    if let Some(w) = map.wobble {
        bpm *= 1.0 + w.depth * (std::f64::consts::TAU * position_bars / w.period_bars).sin();
    }
    bpm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{TempoChange, Wobble};

    fn map(start: f64, changes: Vec<TempoChange>) -> TempoMap {
        TempoMap {
            start_bpm: start,
            changes,
            wobble: None,
        }
    }

    #[test]
    fn constant_tempo() {
        let m = map(120.0, vec![]);
        assert_eq!(bpm_at(&m, -0.5), 120.0);
        assert_eq!(bpm_at(&m, 100.0), 120.0);
    }

    #[test]
    fn step_and_ramp() {
        let m = map(
            120.0,
            vec![
                TempoChange {
                    at_bar: 9,
                    to_bpm: 128.0,
                    over_bars: 0,
                },
                TempoChange {
                    at_bar: 17,
                    to_bpm: 124.0,
                    over_bars: 4,
                },
            ],
        );
        assert_eq!(bpm_at(&m, 7.99), 120.0);
        assert_eq!(bpm_at(&m, 8.0), 128.0);
        assert_eq!(bpm_at(&m, 16.0), 128.0);
        assert_eq!(bpm_at(&m, 18.0), 126.0);
        assert_eq!(bpm_at(&m, 20.0), 124.0);
        assert_eq!(bpm_at(&m, 50.0), 124.0);
    }

    #[test]
    fn wobble_is_bounded() {
        let m = TempoMap {
            start_bpm: 100.0,
            changes: vec![],
            wobble: Some(Wobble {
                depth: 0.01,
                period_bars: 8.0,
            }),
        };
        for i in 0..200 {
            let b = bpm_at(&m, f64::from(i) * 0.1);
            assert!((99.0..=101.0).contains(&b), "{b}");
        }
        assert!((bpm_at(&m, 2.0) - 101.0).abs() < 1e-9);
    }
}

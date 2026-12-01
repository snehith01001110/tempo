//! The beat clock of a synced transition.
//!
//! Master beat `m` is A's beat `a0 + m` and B's beat `b0 + ratio × m`; master beat 0 is the
//! pivot, the overlap is `0..length`. Tempo moves from A's to B's over `-before..length+after`
//! (harmonic interpolation of the two tracks' local beat periods), so each track plays at
//! native speed outside the ramp and both grids coincide inside the overlap.

use crate::track::Prepared;

/// Geometry of one synced transition.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SyncClock {
    /// A's beat index at the pivot.
    pub(crate) a0: usize,
    /// B's beat index at the pivot.
    pub(crate) b0: usize,
    /// B beats per A beat.
    pub(crate) ratio: f64,
    /// Ramp beats before the overlap.
    pub(crate) before: u32,
    /// Overlap length in master beats.
    pub(crate) length: u32,
    /// Ramp beats after the overlap.
    pub(crate) after: u32,
    /// Output duration of each master beat from `-before` to `length + after` (exclusive), in
    /// seconds.
    pub(crate) periods: Vec<f64>,
    /// Largest `|playback ratio − 1|` of either track while it plays in the transition.
    pub(crate) max_deviation: f64,
}

impl SyncClock {
    /// Builds the clock, or `None` if either grid does not cover the transition.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        a: &Prepared,
        a0: usize,
        b: &Prepared,
        b0: usize,
        ratio: f64,
        length: u32,
        max_change_per_bar: f64,
    ) -> Option<Self> {
        let (a_bpm, b_bpm) = (a.bpm()?, b.bpm()?);
        let beats_per_bar = a.grid()?.beats_per_bar.max(1);
        // Ramp long enough for the slope limit, centred on the overlap, in whole bars.
        let q = (b_bpm / ratio) / a_bpm;
        let bars_needed = (q.ln().abs() / (1.0 + max_change_per_bar).ln()).ceil() as u32;
        let needed = bars_needed * u32::from(beats_per_bar);
        let (before, after) = if needed > length {
            let side_bars = (needed - length).div_ceil(2 * u32::from(beats_per_bar));
            let side = side_bars * u32::from(beats_per_bar);
            (side, side)
        } else {
            (0, 0)
        };
        // Coverage: A from -before through length, B from 0 through length + after.
        if a0 < before as usize || a0 + length as usize >= a.beat_count() {
            return None;
        }
        let b_end = b0 as f64 + ratio * f64::from(length + after);
        if b_end > (b.beat_count().checked_sub(1)?) as f64 {
            return None;
        }
        let total = f64::from(before + length + after);
        let mut periods = Vec::with_capacity((before + length + after) as usize);
        let mut max_deviation = 0.0f64;
        for k in 0..(before + length + after) {
            let m = i64::from(k) - i64::from(before);
            let ja = a0 as f64 + m as f64;
            let pa = a.beat_time(ja + 1.0)? - a.beat_time(ja)?;
            let jb = b0 as f64 + ratio * m as f64;
            let pb = b.beat_time(jb + ratio)? - b.beat_time(jb)?;
            if pa <= 0.0 || pb <= 0.0 {
                return None;
            }
            let w = if total > 0.0 {
                (f64::from(k) + 0.5) / total
            } else {
                0.5
            };
            let p = 1.0 / ((1.0 - w) / pa + w / pb);
            if m < i64::from(length) {
                max_deviation = max_deviation.max((pa / p - 1.0).abs());
            }
            if m >= 0 {
                max_deviation = max_deviation.max((pb / p - 1.0).abs());
            }
            periods.push(p);
        }
        Some(Self {
            a0,
            b0,
            ratio,
            before,
            length,
            after,
            periods,
            max_deviation,
        })
    }

    /// Output time of master beat `m` (fractional allowed), given the output time of master
    /// beat `-before`, in seconds.
    pub(crate) fn time_of(&self, start_s: f64, m: f64) -> f64 {
        let k = m + f64::from(self.before);
        if k <= 0.0 {
            return start_s + k * self.periods.first().copied().unwrap_or(0.0);
        }
        let mut t = start_s;
        let whole = k.floor() as usize;
        for p in self.periods.iter().take(whole) {
            t += p;
        }
        if whole < self.periods.len() {
            t += (k - whole as f64) * self.periods[whole];
        } else if let Some(last) = self.periods.last() {
            t += (k - self.periods.len() as f64) * last;
        }
        t
    }

    /// B's time where B is past the ramp and plays natively.
    pub(crate) fn b_native_from(&self, b: &Prepared) -> Option<f64> {
        b.beat_time(self.b0 as f64 + self.ratio * f64::from(self.length + self.after))
    }

    /// A's time where A leaves native playback (the ramp's start).
    pub(crate) fn a_ramp_start(&self, a: &Prepared) -> Option<f64> {
        a.beat_time(self.a0 as f64 - f64::from(self.before))
    }
}

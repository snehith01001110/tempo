//! S6 and S11 (ADR 0022): vocals in a transition, from vocal lines in output time.
//!
//! Lines come from whatever source the audit is given: fixture truth today, the analysis
//! (AN-03) later. A line counts only while its song is audible, so a vocal under a closed
//! fader does not clash.

use crate::meter::{Curves, STEP_S};

/// A song is audible, for S6, within this many LU of its body level (as for S9).
const AUDIBLE_LU: f32 = 15.0;
/// A vocal is gone, for S11, this far below its song's body level, dB.
const GONE_DB: f32 = 20.0;

fn at(c: &Curves, t: f64) -> f32 {
    if c.momentary.is_empty() || t < c.start_s - STEP_S / 2.0 {
        return crate::meter::FLOOR_DB;
    }
    let i = ((t - c.start_s) / STEP_S).round() as usize;
    c.momentary
        .get(i)
        .copied()
        .unwrap_or(crate::meter::FLOOR_DB)
}

fn singing(lines: &[(f64, f64)], t: f64) -> bool {
    lines.iter().any(|(s, e)| *s <= t && t < *e)
}

/// S6: time both songs sing over `from..=to`, in bars of `bar_s` seconds: both have a line at
/// that moment and both are within 15 LU of their body level.
#[allow(clippy::too_many_arguments)]
pub fn vocal_clash_bars(
    a_lines: &[(f64, f64)],
    b_lines: &[(f64, f64)],
    a: &Curves,
    b: &Curves,
    body_a: f32,
    body_b: f32,
    (from, to): (f64, f64),
    bar_s: f64,
) -> f32 {
    let mut t = from;
    let mut n = 0usize;
    while t <= to {
        if singing(a_lines, t)
            && singing(b_lines, t)
            && at(a, t) >= body_a - AUDIBLE_LU
            && at(b, t) >= body_b - AUDIBLE_LU
        {
            n += 1;
        }
        t += STEP_S;
    }
    (n as f64 * STEP_S / bar_s.max(1e-3)) as f32
}

/// S11: the outgoing song is removed mid-line: in the beat before it is gone (from then on
/// its level stays more than 20 dB below its body level), one of its lines is singing while
/// it is still within 20 dB of body. An echo-out (`echoed`) carries the line out on purpose and
/// is never a cut. The search runs over `from..=to`; a song never gone in it is removed at
/// `to`.
pub fn vocal_cut(
    a_lines: &[(f64, f64)],
    a: &Curves,
    body_a: f32,
    (from, to): (f64, f64),
    beat_s: f64,
    echoed: bool,
) -> bool {
    if echoed {
        return false;
    }
    // The first moment from which A stays gone to the end of the window.
    let mut gone = to;
    let mut t = to;
    while t >= from {
        if at(a, t) >= body_a - GONE_DB {
            break;
        }
        gone = t;
        t -= STEP_S;
    }
    let mut t = (gone - beat_s).max(from);
    while t < gone {
        if singing(a_lines, t) && at(a, t) >= body_a - GONE_DB {
            return true;
        }
        t += STEP_S;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(len: f64, level: f32) -> Curves {
        Curves {
            start_s: 0.0,
            momentary: vec![level; (len / STEP_S).round() as usize],
            short_term: Vec::new(),
            bass: Vec::new(),
            onset: Vec::new(),
        }
    }

    #[test]
    fn two_bars_of_both_singing_read_as_two() {
        let a = curve(60.0, -14.0);
        let b = curve(60.0, -14.0);
        // Bars of 2 s; A sings 10 to 20 s, B 16 to 30 s: 4 s together.
        let v = vocal_clash_bars(
            &[(10.0, 20.0)],
            &[(16.0, 30.0)],
            &a,
            &b,
            -14.0,
            -14.0,
            (0.0, 40.0),
            2.0,
        );
        assert!((v - 2.0).abs() < 0.06, "{v}");
        // B faded far down while A sings: no clash.
        let quiet = curve(60.0, -40.0);
        let v = vocal_clash_bars(
            &[(10.0, 20.0)],
            &[(16.0, 30.0)],
            &a,
            &quiet,
            -14.0,
            -14.0,
            (0.0, 40.0),
            2.0,
        );
        assert_eq!(v, 0.0);
    }

    #[test]
    fn leaving_mid_line_is_a_cut_and_between_lines_is_not() {
        // A plays until 30 s, then is gone.
        let mut a = curve(60.0, -14.0);
        for v in &mut a.momentary[300..] {
            *v = -70.0;
        }
        // A line runs 28 to 34 s: A leaves in the middle of it.
        assert!(vocal_cut(
            &[(28.0, 34.0)],
            &a,
            -14.0,
            (20.0, 40.0),
            0.5,
            false
        ));
        // The line ended at 26 s: nothing to cut.
        assert!(!vocal_cut(
            &[(20.0, 26.0)],
            &a,
            -14.0,
            (20.0, 40.0),
            0.5,
            false
        ));
        // An echo-out carries it out on purpose.
        assert!(!vocal_cut(
            &[(28.0, 34.0)],
            &a,
            -14.0,
            (20.0, 40.0),
            0.5,
            true
        ));
    }
}

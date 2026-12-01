//! Sample-accurate evaluation of automation lanes into block buffers.

use dj_core::timeline::AutomationLane;

/// Fills `out[i]` with the lane's value at output sample `t0 + i`, or `neutral` if the lane is
/// absent. Walks the breakpoints once per block (no per-sample search).
#[inline]
pub(crate) fn fill(lane: Option<&AutomationLane>, neutral: f32, t0: u64, out: &mut [f32]) {
    let Some(lane) = lane else {
        out.fill(neutral);
        return;
    };
    let points = &lane.points;
    let Some(first) = points.first() else {
        out.fill(neutral);
        return;
    };
    // Index of the first point strictly after t0.
    let mut next = points.partition_point(|p| p.at <= t0);
    for (i, slot) in out.iter_mut().enumerate() {
        let t = t0 + i as u64;
        while next < points.len() && points[next].at <= t {
            next += 1;
        }
        *slot = if next == 0 {
            first.value
        } else if next == points.len() {
            points[next - 1].value
        } else {
            let (a, b) = (&points[next - 1], &points[next]);
            let x = (t - a.at) as f64 / (b.at - a.at) as f64;
            a.shape.interpolate(a.value, b.value, x)
        };
    }
}

#[cfg(test)]
mod tests {
    use dj_core::timeline::{CurveShape, LanePoint};

    use super::*;

    #[test]
    fn block_fill_matches_the_reference_evaluator() {
        let lane = AutomationLane {
            points: vec![
                LanePoint {
                    at: 100,
                    value: 0.0,
                    shape: CurveShape::EqualPower,
                },
                LanePoint {
                    at: 400,
                    value: 1.0,
                    shape: CurveShape::Exponential,
                },
                LanePoint {
                    at: 700,
                    value: 0.25,
                    shape: CurveShape::Hold,
                },
                LanePoint {
                    at: 900,
                    value: 0.5,
                    shape: CurveShape::Linear,
                },
            ],
        };
        let mut buf = vec![0.0f32; 128];
        for t0 in (0..1_100).step_by(128) {
            fill(Some(&lane), 1.0, t0, &mut buf);
            for (i, v) in buf.iter().enumerate() {
                assert_eq!(
                    *v,
                    lane.value_at(t0 + i as u64).unwrap(),
                    "t={}",
                    t0 + i as u64
                );
            }
        }
    }
}

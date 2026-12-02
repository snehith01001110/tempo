//! A track's waveform (ADR 0028): peaks of the mixer EQ's three bands, split at its own
//! crossovers, so a lane is exactly what that EQ band controls. Offline only.

use dj_core::config::EngineConfig;
use dj_core::visuals::{LaneKind, Waveform, peak_byte};
use dj_dsp::filters::Isolator;

use crate::media::TrackBuffer;

/// The three-band waveform of `track` (played at `cfg.sample_rate_hz`), `frames_per_point`
/// frames a point, from the mid (L+R)/2 signal.
pub fn waveform(track: &TrackBuffer, cfg: &EngineConfig, frames_per_point: u32) -> Waveform {
    let sr = cfg.sample_rate_hz;
    let mut iso = Isolator::new(cfg.eq.low_mid_hz, cfg.eq.mid_high_hz, f64::from(sr));
    let step = frames_per_point.max(1) as usize;
    let n = track.frames().div_ceil(step);
    let (mut low, mut mid, mut high) = (
        Vec::with_capacity(n),
        Vec::with_capacity(n),
        Vec::with_capacity(n),
    );
    let mut peaks = [0.0f32; 3];
    for (i, (l, r)) in track.left.iter().zip(&track.right).enumerate() {
        let (a, b, c) = iso.split(0.5 * (l + r));
        peaks[0] = peaks[0].max(a.abs());
        peaks[1] = peaks[1].max(b.abs());
        peaks[2] = peaks[2].max(c.abs());
        if (i + 1) % step == 0 {
            low.push(peak_byte(peaks[0]));
            mid.push(peak_byte(peaks[1]));
            high.push(peak_byte(peaks[2]));
            peaks = [0.0; 3];
        }
    }
    if low.len() < n {
        low.push(peak_byte(peaks[0]));
        mid.push(peak_byte(peaks[1]));
        high.push(peak_byte(peaks[2]));
    }
    Waveform {
        sample_rate_hz: sr,
        frames_per_point,
        lanes: vec![
            (LaneKind::Low, low),
            (LaneKind::Mid, mid),
            (LaneKind::High, high),
        ],
    }
}

/// The key a waveform is stored under: its version, points and crossovers. A change to any of
/// them makes a new one.
pub fn waveform_key(cfg: &EngineConfig, frames_per_point: u32) -> String {
    format!(
        "v{}:{}:{}:{}:{}",
        dj_core::visuals::WAVEFORM_VERSION,
        cfg.sample_rate_hz,
        frames_per_point,
        cfg.eq.low_mid_hz,
        cfg.eq.mid_high_hz
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, seconds: f64, sr: u32) -> TrackBuffer {
        let n = (seconds * f64::from(sr)) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| (0.8 * (std::f64::consts::TAU * hz * i as f64 / f64::from(sr)).sin()) as f32)
            .collect();
        TrackBuffer {
            left: x.clone(),
            right: x,
        }
    }

    fn mean(v: &[u8]) -> f64 {
        v.iter().map(|x| f64::from(*x)).sum::<f64>() / v.len().max(1) as f64
    }

    #[test]
    fn each_band_lights_only_its_lane() {
        let cfg = EngineConfig::default();
        for (hz, lane) in [(60.0, 0), (1000.0, 1), (10_000.0, 2)] {
            let w = waveform(&tone(hz, 2.0, cfg.sample_rate_hz), &cfg, 256);
            assert_eq!(w.lanes.len(), 3);
            // Skip the filters' settling at the start.
            let means: Vec<f64> = w.lanes.iter().map(|(_, v)| mean(&v[20..])).collect();
            for (k, m) in means.iter().enumerate() {
                if k == lane {
                    assert!(*m > 200.0, "{hz} Hz: lane {k} {m:.0}");
                } else {
                    assert!(
                        *m < 80.0,
                        "{hz} Hz: lane {k} {m:.0} (own {:.0})",
                        means[lane]
                    );
                }
            }
        }
    }

    #[test]
    fn silence_is_zero_and_length_rounds_up() {
        let cfg = EngineConfig::default();
        let t = TrackBuffer {
            left: vec![0.0; 1000],
            right: vec![0.0; 1000],
        };
        let w = waveform(&t, &cfg, 256);
        assert_eq!(w.points(), 4);
        assert!(w.lanes.iter().all(|(_, v)| v.iter().all(|x| *x == 0)));
    }
}

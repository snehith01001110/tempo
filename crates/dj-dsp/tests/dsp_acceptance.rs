//! M2 acceptance for the DSP blocks: limiter ceiling and stretcher allocation behaviour.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use dj_dsp::{Limiter, SignalsmithStretcher, TimeStretcher};

const SR: f64 = 48_000.0;

/// Deterministic hostile programme material: loud square-ish chords, an intersample-peak
/// generator (fs/4 sine at 45 degrees), isolated spikes and bursts.
fn hostile(n: usize) -> (Vec<f32>, Vec<f32>) {
    let mut state = 0x9E37_79B9u32;
    let mut rnd = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state as f32 / u32::MAX as f32) * 2.0 - 1.0
    };
    let mut l = vec![0.0f32; n];
    let mut r = vec![0.0f32; n];
    for i in 0..n {
        let t = i as f64 / SR;
        let section = (t / 2.0) as usize % 4;
        let v = match section {
            0 => 4.0 * ((2.0 * std::f64::consts::PI * 55.0 * t).sin().signum() * 0.8) as f32,
            1 => {
                2.5 * (std::f64::consts::PI / 2.0 * i as f64 + std::f64::consts::FRAC_PI_4).sin()
                    as f32
            }
            2 => {
                if i % 4_800 == 0 {
                    6.0
                } else {
                    0.1 * rnd()
                }
            }
            _ => 3.0 * rnd(),
        };
        l[i] = v;
        r[i] = if section == 3 { 3.0 * rnd() } else { -v };
    }
    (l, r)
}

#[test]
fn limiter_output_never_exceeds_the_ceiling() {
    let ceiling_dbtp = -1.0;
    let mut limiter = Limiter::new(ceiling_dbtp, 0.1, 5.0, 100.0, SR);
    let n = (SR * 8.0) as usize;
    let (mut l, mut r) = hostile(n);
    for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
        limiter.process(cl, cr);
    }
    let mut meter = ebur128::EbuR128::new(2, SR as u32, ebur128::Mode::TRUE_PEAK).unwrap();
    let interleaved: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
    meter.add_frames_f32(&interleaved).unwrap();
    let tp = meter.true_peak(0).unwrap().max(meter.true_peak(1).unwrap());
    let tp_db = 20.0 * tp.log10();
    let sample_peak = l.iter().chain(&r).fold(0.0f32, |m, s| m.max(s.abs()));
    println!(
        "true peak {tp_db:.3} dBTP, sample peak {:.3} dBFS",
        20.0 * f64::from(sample_peak).log10()
    );
    assert!(
        tp_db <= ceiling_dbtp,
        "true peak {tp_db:.3} dBTP above {ceiling_dbtp}"
    );
}

#[test]
fn limiter_is_transparent_below_the_ceiling() {
    let mut limiter = Limiter::new(-1.0, 0.1, 5.0, 100.0, SR);
    let n = 48_000;
    let x: Vec<f32> = (0..n)
        .map(|i| 0.3 * (2.0 * std::f64::consts::PI * 440.0 * i as f64 / SR).sin() as f32)
        .collect();
    let (mut l, mut r) = (x.clone(), x.clone());
    limiter.process(&mut l, &mut r);
    let lat = limiter.latency();
    for i in lat..n {
        assert!((l[i] - x[i - lat]).abs() < 1e-6, "sample {i}");
    }
}

#[test]
fn stretcher_latency_is_input_plus_output() {
    let mut st = SignalsmithStretcher::new(48_000);
    let total = st.input_latency() + st.output_latency();
    let n = 48_000;
    let mut input = vec![0.0f32; n * 2];
    input[2 * 20_000] = 1.0;
    input[2 * 20_000 + 1] = 1.0;
    let mut out = vec![0.0f32; n * 2];
    for (i, o) in input.chunks(256).zip(out.chunks_mut(256)) {
        st.process(i, o);
    }
    let peak = out
        .chunks(2)
        .enumerate()
        .max_by(|a, b| a.1[0].abs().total_cmp(&b.1[0].abs()))
        .unwrap()
        .0;
    assert_eq!(peak, 20_000 + total, "latency {total}");
}

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use super::*;

const SR: f64 = 48_000.0;

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

/// RT60 from the Schroeder energy decay curve of `x`, fitted between −5 and −35 dB (T30).
fn rt60(x: &[f32], sr: f64) -> f64 {
    let mut edc: Vec<f64> = vec![0.0; x.len()];
    let mut acc = 0.0;
    for i in (0..x.len()).rev() {
        acc += f64::from(x[i]) * f64::from(x[i]);
        edc[i] = acc;
    }
    let total = edc[0];
    let db: Vec<f64> = edc.iter().map(|e| 10.0 * (e / total).log10()).collect();
    // Least squares over the T30 range.
    let (from, to) = (
        db.iter().position(|&d| d <= -5.0).unwrap(),
        db.iter().position(|&d| d <= -35.0).unwrap(),
    );
    let n = (to - from) as f64;
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for (i, d) in db.iter().enumerate().take(to).skip(from) {
        let t = i as f64 / sr;
        sx += t;
        sy += d;
        sxx += t * t;
        sxy += t * d;
    }
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    -60.0 / slope
}

fn impulse_response(decay_s: f64, seconds: f64) -> (Vec<f32>, Vec<f32>) {
    let mut reverb = Reverb::new(decay_s, 6_000.0, 200.0, SR);
    let n = (seconds * SR) as usize;
    let mut input = vec![0.0f32; n];
    input[0] = 1.0;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    for k in (0..n).step_by(128) {
        let e = (k + 128).min(n);
        reverb.process(&input[k..e], &input[k..e], &mut l[k..e], &mut r[k..e]);
    }
    (l, r)
}

/// The tail measured in the octave around 500 Hz, where the damping costs almost nothing.
fn band_500(x: &[f32]) -> Vec<f32> {
    let mut lp = [
        Biquad::new(Coefficients::lowpass(707.0, BUTTERWORTH_Q, SR)),
        Biquad::new(Coefficients::lowpass(707.0, BUTTERWORTH_Q, SR)),
    ];
    let mut hp = [
        Biquad::new(Coefficients::highpass(354.0, BUTTERWORTH_Q, SR)),
        Biquad::new(Coefficients::highpass(354.0, BUTTERWORTH_Q, SR)),
    ];
    x.iter()
        .map(|&v| {
            let mut s = f64::from(v);
            for f in lp.iter_mut().chain(hp.iter_mut()) {
                s = f.tick(s);
            }
            s as f32
        })
        .collect()
}

#[test]
fn an_impulse_decays_at_the_set_rate_and_never_grows() {
    for decay in [1.0, 2.0, 4.0] {
        let (l, r) = impulse_response(decay, decay * 1.5);
        let measured_l = rt60(&band_500(&l), SR);
        let measured_r = rt60(&band_500(&r), SR);
        let broadband = rt60(&l, SR);
        println!(
            "decay {decay} s: measured {measured_l:.3} s (left, 500 Hz octave), \
             {measured_r:.3} s (right), {broadband:.3} s broadband"
        );
        for m in [measured_l, measured_r] {
            assert!(
                (m / decay - 1.0).abs() < 0.10,
                "set {decay} s, measured {m:.3} s"
            );
        }
        // No growth: after the build-up, no 50 ms window is louder than the set decay allows
        // from the loudest one (3 dB of slack for the beating of a sparse tail), and once
        // asleep the output stays silent.
        let w = (0.05 * SR) as usize;
        let windows: Vec<f64> = l.chunks(w).map(rms).collect();
        let (top, top_level) = windows
            .iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        let mut worst = f64::NEG_INFINITY;
        for (k, &level) in windows.iter().enumerate().skip(top + 1) {
            if level == 0.0 {
                assert!(windows[k..].iter().all(|&v| v == 0.0));
                break;
            }
            let allowed = -60.0 * ((k - top) * w) as f64 / SR / decay;
            let over = 20.0 * (level / top_level).log10() - allowed;
            worst = worst.max(over);
        }
        println!(
            "decay {decay} s: loudest window at {} ms; worst {worst:+.2} dB over the set decay",
            top * 50
        );
        assert!(top <= 4, "the loudest window is at {} ms", top * 50);
        assert!(
            worst < 3.0,
            "decay {decay}: {worst:.2} dB over the set decay"
        );
        assert!(windows[2] > 0.0);
    }
}

#[test]
fn a_long_tail_stays_bounded_and_falls_asleep() {
    let mut reverb = Reverb::new(10.0, 6_000.0, 200.0, SR);
    let block = 128;
    // A second of full-scale noise, then nothing for 120 s.
    let (mut l, mut r) = (vec![0.0f32; block], vec![0.0f32; block]);
    let mut peak = 0.0f32;
    let mut t = 0u64;
    let mut slept_at = None;
    for b in 0..(121.0 * SR) as usize / block {
        let input: Vec<f32> = (0..block)
            .map(|i| {
                if b * block + i < SR as usize {
                    noise(t + i as u64, 0) as f32
                } else {
                    0.0
                }
            })
            .collect();
        l.fill(0.0);
        r.fill(0.0);
        reverb.process(&input, &input, &mut l, &mut r);
        peak = peak.max(l.iter().chain(&r).fold(0.0, |m, v| m.max(v.abs())));
        if slept_at.is_none() && reverb.asleep() {
            slept_at = Some(t as f64 / SR);
        }
        t += block as u64;
    }
    println!("10 s decay: peak {peak:.3}, asleep after {slept_at:?} s");
    assert!(peak < 4.0, "{peak}");
    // 120 dB at 6 dB a second, after the second of input.
    let slept = slept_at.unwrap();
    assert!((15.0..30.0).contains(&slept), "{slept}");
    assert!(l.iter().chain(&r).all(|&v| v == 0.0));
}

#[test]
fn a_sustained_send_comes_back_near_its_own_level() {
    for decay in [1.0, 4.0] {
        let mut reverb = Reverb::new(decay, 20_000.0, 20.0, SR);
        let n = (6.0 * SR) as usize;
        let input: Vec<f32> = (0..n).map(|t| 0.3 * noise(t as u64, 1) as f32).collect();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        for k in (0..n).step_by(128) {
            let e = (k + 128).min(n);
            reverb.process(&input[k..e], &input[k..e], &mut l[k..e], &mut r[k..e]);
        }
        let tail = n / 2..n;
        let db = 20.0 * (rms(&l[tail.clone()]) / rms(&input[tail])).log10();
        println!("decay {decay} s: sustained wet at {db:+.2} dB of the send");
        assert!(db.abs() < 3.0, "{db}");
    }
}

#[test]
fn the_riser_is_repeatable_at_its_level_and_rises() {
    let n = (2.0 * SR) as usize;
    let render = |t0: u64, hz: f32| {
        let mut riser = Riser::new(2.0, SR);
        let level = vec![0.1f32; n];
        let hz = vec![hz; n];
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        riser.process(t0, &level, &hz, &mut l, &mut r);
        (l, r)
    };
    let once = render(1_000, 1_000.0);
    assert!(once == render(1_000, 1_000.0), "two renders differ");
    assert!(once.0 != once.1, "the channels are the same noise");
    for hz in [200.0, 1_000.0, 5_000.0] {
        let (l, _) = render(0, hz);
        let db = 20.0 * (rms(&l[n / 4..]) / 0.1).log10();
        println!("riser at {hz} Hz: RMS {db:+.2} dB of the level");
        assert!(db.abs() < 1.5, "{hz} Hz: {db}");
    }
    // A sweep from 200 Hz to 8 kHz: zero crossings per 250 ms rise from window to window.
    let mut riser = Riser::new(2.0, SR);
    let level = vec![0.1f32; n];
    let hz: Vec<f32> = (0..n)
        .map(|i| (200.0 * (40.0f64).powf(i as f64 / n as f64)) as f32)
        .collect();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    riser.process(0, &level, &hz, &mut l, &mut r);
    let w = (0.25 * SR) as usize;
    let crossings: Vec<usize> = l
        .chunks(w)
        .map(|c| {
            c.windows(2)
                .filter(|p| (p[0] < 0.0) != (p[1] < 0.0))
                .count()
        })
        .collect();
    println!("riser sweep, zero crossings per 250 ms: {crossings:?}");
    for p in crossings.windows(2) {
        assert!(p[1] > p[0], "{crossings:?}");
    }
    assert!(crossings[crossings.len() - 1] > 5 * crossings[0]);
}

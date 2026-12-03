#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use super::*;

const ENGINE: u32 = 48_000;

/// A stereo sine at the engine's rate; the right channel at half the level.
struct Sine {
    phase: f64,
    step: f64,
    amp: f32,
}

impl Sine {
    fn new(freq_hz: f64, rate_hz: u32, amp: f32) -> Self {
        Self {
            phase: 0.0,
            step: std::f64::consts::TAU * freq_hz / f64::from(rate_hz),
            amp,
        }
    }
}

impl FrameSource for Sine {
    fn fill(&mut self, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2) {
            let v = self.amp * self.phase.sin() as f32;
            frame[0] = v;
            frame[1] = 0.5 * v;
            self.phase = (self.phase + self.step) % std::f64::consts::TAU;
        }
    }
}

/// Counts the frames taken.
struct Ramp(u64);

impl FrameSource for Ramp {
    fn fill(&mut self, out: &mut [f32]) {
        for frame in out.chunks_exact_mut(2) {
            self.0 += 1;
            frame[0] = (self.0 % 1000) as f32 / 1000.0;
            frame[1] = -frame[0];
        }
    }
}

fn formats(rates: &[u32], channels: u16, current: Option<(u32, u16)>) -> DeviceFormats {
    DeviceFormats {
        current,
        supported: rates
            .iter()
            .map(|&r| SupportedFormat::at(r, channels))
            .collect(),
    }
}

fn format(sample_rate_hz: u32, channels: u16) -> DeviceFormat {
    DeviceFormat {
        sample_rate_hz,
        channels,
    }
}

#[test]
fn the_engine_rate_is_kept_when_the_device_offers_it() {
    let f = formats(&[44_100, 48_000, 96_000], 2, Some((44_100, 2)));
    assert_eq!(choose_format(ENGINE, &f), format(48_000, 2));
}

#[test]
fn a_device_without_the_engine_rate_is_opened_at_its_own() {
    // Bluetooth A2DP: 44.1 kHz only.
    let a2dp = formats(&[44_100], 2, Some((44_100, 2)));
    assert_eq!(choose_format(ENGINE, &a2dp), format(44_100, 2));
    // Hands-free: 16 or 24 kHz, mono.
    let hfp = formats(&[16_000, 24_000], 1, Some((24_000, 1)));
    assert_eq!(choose_format(ENGINE, &hfp), format(24_000, 1));
    // High rates only, running at 88.2.
    let hi = formats(&[88_200, 96_000], 2, Some((88_200, 2)));
    assert_eq!(choose_format(ENGINE, &hi), format(88_200, 2));
    // The engine at 44.1 on a 48 kHz-only device.
    let only48 = formats(&[48_000], 2, Some((48_000, 2)));
    assert_eq!(choose_format(44_100, &only48), format(48_000, 2));
}

#[test]
fn without_a_current_rate_the_nearest_offered_rate_wins() {
    let f = formats(&[16_000, 44_100, 96_000], 2, None);
    assert_eq!(choose_format(ENGINE, &f).sample_rate_hz, 44_100);
    // A tie goes to the higher rate.
    let tie = formats(&[47_000, 49_000], 2, None);
    assert_eq!(choose_format(ENGINE, &tie).sample_rate_hz, 49_000);
    // A continuous range that holds the engine's rate.
    let range = DeviceFormats {
        current: Some((44_100, 2)),
        supported: vec![SupportedFormat {
            min_rate_hz: 8_000,
            max_rate_hz: 192_000,
            channels: 2,
        }],
    };
    assert_eq!(choose_format(ENGINE, &range), format(48_000, 2));
    // A range below the engine's rate: its top.
    let low = DeviceFormats {
        current: None,
        supported: vec![SupportedFormat {
            min_rate_hz: 8_000,
            max_rate_hz: 32_000,
            channels: 1,
        }],
    };
    assert_eq!(choose_format(ENGINE, &low), format(32_000, 1));
}

#[test]
fn channels_are_stereo_when_offered_else_the_device_own() {
    let multi = DeviceFormats {
        current: Some((48_000, 8)),
        supported: vec![SupportedFormat::at(48_000, 8)],
    };
    assert_eq!(choose_format(ENGINE, &multi), format(48_000, 8));
    let both = DeviceFormats {
        current: Some((48_000, 1)),
        supported: vec![
            SupportedFormat::at(48_000, 1),
            SupportedFormat::at(48_000, 2),
        ],
    };
    assert_eq!(choose_format(ENGINE, &both), format(48_000, 2));
    // A device that says nothing: the engine's format.
    assert_eq!(
        choose_format(ENGINE, &DeviceFormats::default()),
        format(48_000, 2)
    );
    // One that only says what it runs at.
    let current = DeviceFormats {
        current: Some((44_100, 1)),
        supported: Vec::new(),
    };
    assert_eq!(choose_format(ENGINE, &current), format(44_100, 1));
}

#[test]
fn same_rate_stereo_passes_through_bit_for_bit() {
    let mut a = DeviceAdapter::new(ENGINE, format(ENGINE, 2), 3.0, false).unwrap();
    assert!(!a.resamples());
    let (mut via, mut direct) = (Ramp(0), Ramp(0));
    for size in [512usize, 471, 1, 4096] {
        let mut got = vec![0.0; 2 * size];
        let mut want = vec![0.0; 2 * size];
        a.fill(&mut via, &mut got);
        direct.fill(&mut want);
        assert_eq!(got, want);
    }
}

#[test]
fn channels_are_mapped_and_nothing_is_lost() {
    // Mono: the mean; six channels: left and right first, silence after.
    let mut mono = DeviceAdapter::new(ENGINE, format(ENGINE, 1), 3.0, false).unwrap();
    let mut six = DeviceAdapter::new(ENGINE, format(ENGINE, 6), 3.0, false).unwrap();
    let (mut src1, mut src6, mut reference) = (Ramp(0), Ramp(0), Ramp(0));
    let mut want = vec![0.0; 2 * 3000];
    reference.fill(&mut want);
    let mut got1 = Vec::new();
    let mut got6 = Vec::new();
    for size in [100usize, 1000, 333, 1567] {
        let mut b1 = vec![1.0; size];
        let mut b6 = vec![1.0; 6 * size];
        mono.fill(&mut src1, &mut b1);
        six.fill(&mut src6, &mut b6);
        got1.extend(b1);
        got6.extend(b6);
    }
    for i in 0..3000 {
        assert_eq!(got1[i], 0.5 * (want[2 * i] + want[2 * i + 1]));
        assert_eq!(&got6[6 * i..6 * i + 2], &want[2 * i..2 * i + 2]);
        assert!(got6[6 * i + 2..6 * i + 6].iter().all(|&v| v == 0.0));
    }
}

#[test]
fn a_reopened_device_fades_in_and_a_retired_one_fades_out_without_taking_more() {
    let mut a = DeviceAdapter::new(ENGINE, format(ENGINE, 2), 3.0, true).unwrap();
    let mut src = Sine::new(1_000.0, ENGINE, 0.5);
    // Start the sine at its steepest point, where a cut would click hardest.
    src.phase = 0.0;
    let mut out = vec![0.0; 2 * 512];
    a.fill(&mut src, &mut out);
    assert_eq!(out[0], 0.0);
    let left: Vec<f32> = out.chunks_exact(2).map(|f| f[0]).collect();
    let step = left
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0f32, f32::max);
    let natural = std::f32::consts::TAU * 1_000.0 / ENGINE as f32 * 0.5;
    println!("fade-in: largest step {step:.5} (the sine's own {natural:.5})");
    assert!(step <= natural * 1.1, "{step} vs {natural}");
    a.fade_out();
    let before = src.phase;
    for _ in 0..4 {
        a.fill(&mut src, &mut out);
    }
    assert!(a.faded_out());
    // Silent now, and the source is no longer read.
    let taken = src.phase;
    a.fill(&mut src, &mut out);
    assert!(out.iter().all(|&v| v == 0.0));
    assert_eq!(src.phase, taken);
    assert_ne!(before, taken);
}

/// Least-squares fit of a sine at `freq_hz` to `x`: (amplitude, residual RMS).
fn fit(x: &[f32], freq_hz: f64, rate_hz: u32) -> (f64, f64) {
    let w = std::f64::consts::TAU * freq_hz / f64::from(rate_hz);
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (n, &v) in x.iter().enumerate() {
        let (s, c) = (w * n as f64).sin_cos();
        ss += s * s;
        cc += c * c;
        sc += s * c;
        xs += f64::from(v) * s;
        xc += f64::from(v) * c;
    }
    let det = ss * cc - sc * sc;
    let a = (xs * cc - xc * sc) / det;
    let b = (xc * ss - xs * sc) / det;
    let mut res = 0.0;
    for (n, &v) in x.iter().enumerate() {
        let (s, c) = (w * n as f64).sin_cos();
        let e = f64::from(v) - (a * s + b * c);
        res += e * e;
    }
    ((a * a + b * b).sqrt(), (res / x.len() as f64).sqrt())
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| f64::from(v).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// One second of the left channel at `device_hz` for a sine at `freq_hz`, after the
/// converter's delay.
fn converted(freq_hz: f64, device_hz: u32, amp: f32) -> Vec<f32> {
    let mut a = DeviceAdapter::new(ENGINE, format(device_hz, 2), 3.0, false).unwrap();
    assert!(a.resamples());
    let mut src = Sine::new(freq_hz, ENGINE, amp);
    let skip = a.delay_frames() + 1024;
    let total = skip + device_hz as usize;
    let mut out = Vec::with_capacity(2 * total);
    let mut buf = vec![0.0; 2 * 441];
    while out.len() < 2 * total {
        a.fill(&mut src, &mut buf);
        out.extend_from_slice(&buf);
    }
    out.chunks_exact(2)
        .skip(skip)
        .take(device_hz as usize)
        .map(|f| f[0])
        .collect()
}

#[test]
fn the_resampler_is_flat_in_the_passband_and_clean() {
    for device_hz in [44_100u32, 88_200, 96_000, 24_000, 16_000] {
        let top = (0.9 * f64::from(device_hz.min(ENGINE)) / 2.0).min(20_000.0);
        let mut worst_gain = 0.0f64;
        let mut worst_snr = f64::INFINITY;
        for freq in [50.0, 440.0, 1_000.0, 0.5 * top, top] {
            let x = converted(freq, device_hz, 0.5);
            let (amp, res) = fit(&x, freq, device_hz);
            let gain_db = 20.0 * (amp / 0.5).log10();
            let snr_db = 20.0 * (amp / std::f64::consts::SQRT_2 / res).log10();
            worst_gain = worst_gain.max(gain_db.abs());
            worst_snr = worst_snr.min(snr_db);
        }
        println!(
            "48000 -> {device_hz} Hz: passband to {top:.0} Hz within ±{worst_gain:.4} dB, \
             signal to residual at least {worst_snr:.1} dB"
        );
        assert!(worst_gain < 0.1, "{device_hz}: {worst_gain} dB");
        assert!(worst_snr > 90.0, "{device_hz}: {worst_snr} dB");
    }
}

#[test]
fn tones_above_the_device_nyquist_do_not_alias() {
    for (device_hz, freq) in [
        (44_100u32, 23_000.0),
        (44_100, 22_500.0),
        (24_000, 15_000.0),
        (16_000, 10_000.0),
        (16_000, 20_000.0),
    ] {
        let x = converted(freq, device_hz, 0.5);
        let level_db = 20.0 * (rms(&x) / (0.5 / std::f64::consts::SQRT_2)).log10();
        println!("48000 -> {device_hz} Hz: a {freq} Hz tone leaves {level_db:.1} dB");
        assert!(level_db < -80.0, "{device_hz}/{freq}: {level_db} dB");
    }
}

#[test]
fn resampling_keeps_time_exact() {
    // Ten seconds of device frames take ten seconds of engine frames, give or take a chunk.
    for device_hz in [44_100u32, 16_000, 96_000] {
        let mut a = DeviceAdapter::new(ENGINE, format(device_hz, 2), 3.0, false).unwrap();
        let mut src = Ramp(0);
        let mut out = vec![0.0; 2 * 100];
        for _ in 0..(10 * device_hz as usize / 100) {
            a.fill(&mut src, &mut out);
        }
        let expected = 10 * u64::from(ENGINE);
        let taken = src.0;
        println!("48000 -> {device_hz} Hz: 10 s of device frames took {taken} engine frames");
        assert!(
            taken.abs_diff(expected) <= 6 * RESAMPLE_CHUNK as u64,
            "{taken}"
        );
    }
}

#[test]
fn reopen_attempts_back_off_and_hurry_on_a_new_device() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let mut p = ReopenPacing::new(ms(500), ms(4_000));
    assert!(p.due(t0));
    assert!(p.failed(t0, "Sample rate 48000 Hz is not supported"));
    assert!(!p.due(t0 + ms(499)));
    assert!(p.due(t0 + ms(500)));
    // The same error again is not new; waits double up to the cap.
    let mut at = t0 + ms(500);
    let mut waits = Vec::new();
    for _ in 0..6 {
        assert!(!p.failed(at, "Sample rate 48000 Hz is not supported"));
        let mut wait = ms(0);
        while !p.due(at + wait) {
            wait += ms(10);
        }
        waits.push(wait.as_millis());
        at += wait;
    }
    assert_eq!(waits, [1_000, 2_000, 4_000, 4_000, 4_000, 4_000]);
    assert_eq!(p.failures(), 7);
    assert_eq!(p.error(), Some("Sample rate 48000 Hz is not supported"));
    assert!(p.failed(at, "no default output device"));
    p.hurry();
    assert!(p.due(at));
    p.succeeded();
    assert_eq!(p.error(), None);
    assert_eq!(p.failures(), 0);
    assert_eq!(p.next_wait(), ms(500));
}

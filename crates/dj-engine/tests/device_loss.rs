//! GW-06: the output device lost mid-set, simulated the way CoreAudio reports it through
//! `cpal` (ADR 0044): unplugged with no other device (the stream stops and reports itself lost),
//! its rate changed under the stream (invalidated), silent without a word (stalled), refusing to
//! start (busy), overloaded. `MockOutput` runs the same reopen logic as `CpalOutput`; only the
//! device is simulated. The test on real hardware stays with the owner.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::time::Duration;

use dj_engine::{AudioOutput, DeviceFormats, FrameSource, MockOutput, SupportedFormat};

const SR: u32 = 48_000;
const BUFFER: u32 = 512;
/// One callback of device time at 48 kHz.
const TICK_S: f64 = BUFFER as f64 / SR as f64;
/// The reopen's fade-in (3 ms at 48 kHz), in frames.
const FADE: usize = 144;

/// A source that counts: frame k carries k on both channels, so a lost, repeated or restarted
/// frame shows.
struct Counter(u64);

impl FrameSource for Counter {
    fn fill(&mut self, out: &mut [f32]) {
        for frame in out.chunks_mut(2) {
            frame.fill(self.0 as f32);
            self.0 += 1;
        }
    }
}

fn device(rates: &[u32], channels: u16) -> DeviceFormats {
    DeviceFormats {
        current: Some((rates[0], channels)),
        supported: rates
            .iter()
            .map(|&r| SupportedFormat::at(r, channels))
            .collect(),
    }
}

/// A counting set on a 48 kHz stereo mock device, ten callbacks in (frames 0 to 5,119 heard).
fn playing() -> MockOutput {
    let mut out = MockOutput::new(SR, BUFFER);
    out.start(Box::new(Counter(0))).unwrap();
    for _ in 0..10 {
        out.callback();
        assert!(out.maintain().unwrap().is_none());
    }
    assert_eq!(out.status().frames_played, 5_120);
    out
}

/// Seconds of device time.
fn secs(d: Duration) -> f64 {
    d.as_secs_f64()
}

/// Drives callbacks and `maintain` (as the control loop does) for `seconds` or until the device
/// reopens; returns the device time of each failed attempt and whether it reopened.
fn drive(out: &mut MockOutput, seconds: f64) -> (Vec<f64>, bool) {
    let end = secs(out.elapsed()) + seconds;
    let mut failed = Vec::new();
    while secs(out.elapsed()) < end {
        match out.maintain() {
            Ok(Some(_)) => return (failed, true),
            Ok(None) => {}
            Err(_) => failed.push(secs(out.elapsed())),
        }
        let open = out.format().is_some();
        let heard = out.callback();
        if !open {
            assert!(
                heard.iter().all(|&v| v == 0.0),
                "a closed device plays silence"
            );
        }
    }
    (failed, false)
}

/// After a reopen at 48 kHz stereo: the next callback goes on at frame `next`, faded in over
/// its first 3 ms and exact after.
fn goes_on_at(out: &mut MockOutput, next: u64) {
    let heard = out.callback().to_vec();
    for f in 0..BUFFER as usize {
        let want = (next + f as u64) as f32;
        let got = heard[2 * f];
        if f < FADE {
            assert!(
                (0.0..=want).contains(&got),
                "frame {f}: {got} (fade-in of {want})"
            );
        } else {
            assert_eq!(got, want, "frame {f}");
        }
    }
    println!(
        "goes on at frame {next}: first sample {} (faded in), frame {FADE} = {}",
        heard[0],
        heard[2 * FADE]
    );
}

/// Each attempt's time against the wanted one, within a callback.
fn assert_at(attempts: &[f64], want: &[f64]) {
    assert_eq!(attempts.len(), want.len(), "{attempts:?} vs {want:?}");
    for (a, w) in attempts.iter().zip(want) {
        assert!((a - w).abs() <= TICK_S + 1e-9, "{attempts:?} vs {want:?}");
    }
}

#[test]
fn a_device_unplugged_mid_set_is_retried_at_growing_intervals_and_the_set_goes_on_where_it_was() {
    let mut out = playing();
    // Unplugged, no other output: the stream stops and reports itself lost.
    out.switch_device(DeviceFormats::default());
    assert!(out.status().device_lost);
    let lost_at = secs(out.elapsed());
    let (failed, reopened) = drive(&mut out, 20.0);
    assert!(!reopened);
    let attempts: Vec<f64> = failed.iter().map(|t| t - lost_at).collect();
    println!("unplugged: attempts at {attempts:.3?} s");
    // At once, then 0.5, 1, 2, 4, 8 s apart (engine.output.reopen_retry_ms, _max_ms).
    assert_at(&attempts, &[0.0, 0.5, 1.5, 3.5, 7.5, 15.5]);
    let st = out.status();
    assert!(st.device_lost && st.open.is_none());
    assert_eq!(
        st.error.as_deref(),
        Some("no output device available: no default output device")
    );
    assert_eq!(st.frames_played, 5_120, "nothing taken while gone");

    // Plugged back in: found at the next look (every 250 ms), not at the paced retry.
    let back_at = secs(out.elapsed());
    out.switch_device(device(&[SR], 2));
    let (failed, reopened) = drive(&mut out, 1.0);
    let waited = secs(out.elapsed()) - back_at;
    println!("plugged back: reopened after {:.0} ms", waited * 1e3);
    assert!(reopened && failed.is_empty());
    assert!(waited <= 0.25 + TICK_S, "{waited}");
    let st = out.status();
    assert!(!st.device_lost);
    assert_eq!((st.reopens, st.error), (1, None));
    goes_on_at(&mut out, 5_120);

    // Stopping releases the device: silence, and nothing reopens it.
    out.stop().unwrap();
    assert!(out.callback().iter().all(|&v| v == 0.0));
    assert!(out.maintain().unwrap().is_none());
    assert_eq!(out.status().frames_played, 5_632);
}

#[test]
fn a_device_whose_rate_changes_under_the_stream_is_reopened_at_once_at_the_new_rate() {
    let mut out = playing();
    // Another program sets the device to 44.1 kHz only: CoreAudio invalidates the stream.
    out.change_format(device(&[44_100], 2));
    assert!(out.status().device_lost);
    out.callback();
    let info = out.maintain().unwrap().expect("reopened at once");
    println!("rate changed under the stream: reopened at {info:?}");
    assert_eq!(
        (info.sample_rate_hz, info.channels, info.resampled),
        (44_100, 2, true)
    );
    assert_eq!(out.status().reopens, 1);
    // Converted from here on: 0.5 s of 44.1 kHz callbacks take 0.5 s of engine frames, give
    // or take the converter's lead.
    let before = out.status().frames_played;
    let callbacks = (0.5 * 44_100.0 / f64::from(BUFFER)) as u64;
    for _ in 0..callbacks {
        out.callback();
        assert!(out.maintain().unwrap().is_none());
    }
    assert_eq!(
        out.status().frames_played - before,
        callbacks * u64::from(BUFFER)
    );
}

#[test]
fn a_device_that_stops_calling_back_is_reopened_after_two_seconds() {
    let mut out = playing();
    let stalled_at = secs(out.elapsed());
    out.stall_device();
    // No error: the stream is open as far as anyone was told.
    assert!(!out.status().device_lost);
    let (failed, reopened) = drive(&mut out, 5.0);
    let waited = secs(out.elapsed()) - stalled_at;
    println!("stalled: reopened after {waited:.3} s");
    assert!(reopened && failed.is_empty());
    assert!((2.0..=2.0 + TICK_S + 1e-9).contains(&waited), "{waited}");
    assert_eq!(out.status().reopens, 1);
    goes_on_at(&mut out, 5_120);
}

#[test]
fn a_device_that_will_not_start_is_paced_and_a_new_device_is_tried_at_once() {
    let mut out = playing();
    out.refuse_opens(4, "device busy");
    out.lose_device();
    let lost_at = secs(out.elapsed());
    // Busy four times: at once, then 0.5, 1 and 2 s apart; the next retry would wait 4 s.
    let (failed, reopened) = drive(&mut out, 4.0);
    assert!(!reopened);
    let attempts: Vec<f64> = failed.iter().map(|t| t - lost_at).collect();
    println!("busy: attempts at {attempts:.3?} s");
    assert_at(&attempts, &[0.0, 0.5, 1.5, 3.5]);
    let error = out.status().error.unwrap();
    assert_eq!(
        error,
        "output stream error: the mock device would not start: device busy"
    );
    // The system's output moves to another device (a Bluetooth speaker) during the wait: tried
    // at the next look, not at 7.5 s.
    let moved_at = secs(out.elapsed());
    out.switch_device(device(&[44_100], 2));
    let (failed, reopened) = drive(&mut out, 1.0);
    let waited = secs(out.elapsed()) - moved_at;
    println!(
        "a new device during the wait: reopened after {:.0} ms",
        waited * 1e3
    );
    assert!(reopened && failed.is_empty());
    assert!(waited <= 0.25 + TICK_S, "{waited}");
    let st = out.status();
    assert_eq!(st.open.map(|i| i.sample_rate_hz), Some(44_100));
    assert_eq!((st.reopens, st.error), (1, None));
}

#[test]
fn an_overload_is_counted_and_the_stream_kept() {
    let mut out = playing();
    out.overload();
    let st = out.status();
    assert_eq!((st.xruns, st.reopens, st.device_lost), (1, 0, false));
    assert!(out.maintain().unwrap().is_none());
    // The same stream goes on: no fade, the very next frame.
    let heard = out.callback().to_vec();
    assert_eq!(heard[0], 5_120.0);
    assert_eq!(out.status().reopens, 0);
}

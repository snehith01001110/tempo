//! The warmed-up stretcher does not grow its buffers while processing. Alone in its own test
//! binary because it measures the whole process's heap.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

#[cfg(target_os = "macos")]
use dj_dsp::{SignalsmithStretcher, TimeStretcher};

/// Bytes currently in use in the default malloc zone (macOS). Capacity growth inside the
/// stretcher would change it; transient allocate-and-free pairs would not, so this checks the
/// one allocation path the stretcher's source has (growth of its peak list).
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn heap_in_use() -> usize {
    let mut stats = libc::malloc_statistics_t {
        blocks_in_use: 0,
        size_in_use: 0,
        max_size_in_use: 0,
        size_allocated: 0,
    };
    // SAFETY: a null zone means "all zones"; `stats` is a valid, writable struct.
    unsafe { libc::malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    stats.size_in_use
}

#[cfg(target_os = "macos")]
#[test]
fn warmed_up_stretcher_does_not_grow_its_buffers() {
    let mut st = SignalsmithStretcher::new(48_000);
    let block = 128;
    let mut state = 12345u32;
    let signals: Vec<Vec<f32>> = (0..4)
        .map(|kind| {
            (0..block * 8 * 2)
                .map(|i| match kind {
                    0 => 0.0,
                    1 => (i as f32 * 0.05).sin(),
                    2 => {
                        state ^= state << 13;
                        state ^= state >> 17;
                        state ^= state << 5;
                        (state as f32 / u32::MAX as f32) * 2.0 - 1.0
                    }
                    _ => ((i as f32 * 0.31).sin() + (i as f32 * 0.017).sin()) * 0.5,
                })
                .collect()
        })
        .collect();
    let mut out = vec![0.0f32; block * 2];
    let before = heap_in_use();
    for round in 0..2_000 {
        let sig = &signals[round % 4];
        let input_frames = [block, block + 6, block - 6, 2 * block][round % 4];
        if round % 500 == 0 {
            st.set_pitch_semitones(if round % 1_000 == 0 { 1.0 } else { 0.0 });
        }
        st.process(&sig[..input_frames * 2], &mut out);
    }
    let after = heap_in_use();
    println!("heap in use before {before}, after {after}");
    assert_eq!(
        before, after,
        "the stretcher grew a buffer while processing"
    );
}

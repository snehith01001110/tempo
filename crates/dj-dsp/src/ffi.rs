//! The C interface to the vendored Signalsmith Stretch (`cpp/stretch.cpp`, built by `build.rs`).

use std::ffi::{c_double, c_float, c_int};
use std::ptr::NonNull;

#[repr(C)]
struct RawStretch {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn dj_stretch_new(channels: c_int, sample_rate: c_float, split: bool) -> *mut RawStretch;
    fn dj_stretch_free(s: *mut RawStretch);
    fn dj_stretch_reset(s: *mut RawStretch);
    fn dj_stretch_input_latency(s: *const RawStretch) -> c_int;
    fn dj_stretch_output_latency(s: *const RawStretch) -> c_int;
    fn dj_stretch_interval(s: *const RawStretch) -> c_int;
    fn dj_stretch_set_transpose_semitones(s: *mut RawStretch, semitones: c_float);
    fn dj_stretch_seek(s: *mut RawStretch, input: *const c_float, frames: c_int, rate: c_double);
    fn dj_stretch_process(
        s: *mut RawStretch,
        input: *const c_float,
        in_frames: c_int,
        output: *mut c_float,
        out_frames: c_int,
    );
}

/// One Signalsmith Stretch instance, default preset, interleaved buffers.
pub(crate) struct Stretch {
    raw: NonNull<RawStretch>,
    channels: usize,
}

// SAFETY: the instance is owned by this value alone and has no thread affinity; `&mut self`
// serialises every call that changes it.
unsafe impl Send for Stretch {}

impl Stretch {
    /// The default preset for `channels` at `sample_rate`; with `split`, each periodic step's
    /// work is spread over the interval before it (one interval more output latency).
    pub(crate) fn new(channels: usize, sample_rate: u32, split: bool) -> Self {
        let ch = c_int::try_from(channels).unwrap_or(c_int::MAX);
        // SAFETY: plain values in; the C side allocates and returns an owned instance.
        let raw = unsafe { dj_stretch_new(ch, sample_rate as c_float, split) };
        // `new` throws (aborting through the C boundary) rather than return null; this only
        // turns a broken invariant into a clear stop.
        let Some(raw) = NonNull::new(raw) else {
            std::process::abort();
        };
        Self { raw, channels }
    }

    pub(crate) fn reset(&mut self) {
        // SAFETY: `raw` is a live instance owned by `self`.
        unsafe { dj_stretch_reset(self.raw.as_ptr()) }
    }

    pub(crate) fn input_latency(&self) -> usize {
        // SAFETY: `raw` is a live instance owned by `self`.
        usize::try_from(unsafe { dj_stretch_input_latency(self.raw.as_ptr()) }).unwrap_or(0)
    }

    pub(crate) fn output_latency(&self) -> usize {
        // SAFETY: `raw` is a live instance owned by `self`.
        usize::try_from(unsafe { dj_stretch_output_latency(self.raw.as_ptr()) }).unwrap_or(0)
    }

    pub(crate) fn interval(&self) -> usize {
        // SAFETY: `raw` is a live instance owned by `self`.
        usize::try_from(unsafe { dj_stretch_interval(self.raw.as_ptr()) }).unwrap_or(0)
    }

    pub(crate) fn set_transpose_semitones(&mut self, semitones: f32) {
        // SAFETY: `raw` is a live instance owned by `self`.
        unsafe { dj_stretch_set_transpose_semitones(self.raw.as_ptr(), semitones) }
    }

    fn frames(&self, interleaved: &[f32]) -> c_int {
        c_int::try_from(interleaved.len() / self.channels.max(1)).unwrap_or(c_int::MAX)
    }

    pub(crate) fn seek(&mut self, input: &[f32], rate: f64) {
        let frames = self.frames(input);
        // SAFETY: the C side reads `frames * channels` samples from `input`, which holds at
        // least that many.
        unsafe { dj_stretch_seek(self.raw.as_ptr(), input.as_ptr(), frames, rate) }
    }

    pub(crate) fn process(&mut self, input: &[f32], output: &mut [f32]) {
        let (fin, fout) = (self.frames(input), self.frames(output));
        // SAFETY: the C side reads `fin * channels` samples from `input` and writes
        // `fout * channels` into `output`; both slices hold at least that many, and they are
        // distinct (one shared, one exclusive borrow).
        unsafe {
            dj_stretch_process(
                self.raw.as_ptr(),
                input.as_ptr(),
                fin,
                output.as_mut_ptr(),
                fout,
            )
        }
    }
}

impl Drop for Stretch {
    fn drop(&mut self) {
        // SAFETY: `raw` came from `dj_stretch_new` and is freed once, here.
        unsafe { dj_stretch_free(self.raw.as_ptr()) }
    }
}

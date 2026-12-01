//! Live playback: a renderer running ahead of the output device into a lock-free ring.
//!
//! Three parts, one per thread:
//!
//! - [`Renderer`] (render thread): renders 128-frame blocks while the ring has room, swaps in
//!   new timelines at their start sample, and hands retired ones back. Real-time safe.
//! - [`RingSource`] (device callback): copies frames out of the ring. On underrun it fades to
//!   silence over a few milliseconds and counts an xrun; when frames return it fades back in.
//! - [`Controller`] (control thread): sends prepared timelines, drops retired ones (the
//!   janitor), and reads the published status.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

use dj_core::config::EngineConfig;

use crate::engine::{Engine, PreparedTimeline};
use crate::output::FrameSource;

/// Prepared timelines that may wait in each queue.
const QUEUE_SLOTS: usize = 8;
/// How long the render thread sleeps when the ring is full.
const RENDER_IDLE: Duration = Duration::from_millis(1);

/// State published by the renderer and the device callback.
#[derive(Debug, Default)]
struct Shared {
    /// Next output sample the renderer will produce.
    rendered: AtomicU64,
    /// Frames the device has taken.
    played: AtomicU64,
    /// Device callbacks that could not be fully served.
    xruns: AtomicU64,
    /// Peak of the most recent block, as `f32` bits.
    block_peak: AtomicU32,
    /// Samples since the output last rose above the silence threshold.
    quiet_run: AtomicU64,
    /// Revision of the timeline the renderer is playing.
    revision: AtomicU64,
    /// Output sample at which that revision took over.
    revision_start: AtomicU64,
    /// Stretcher re-seeks so far.
    resyncs: AtomicU64,
    /// Timelines dropped because the queue was full.
    dropped_timelines: AtomicU64,
}

/// A snapshot of the live engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveStatus {
    /// Next output sample the renderer will produce (timeline time).
    pub rendered: u64,
    /// Frames the device has played.
    pub played: u64,
    /// Underruns so far.
    pub xruns: u64,
    /// Consecutive samples of output below the silence threshold, up to now.
    pub quiet_samples: u64,
    /// Revision of the timeline playing.
    pub revision: u64,
    /// Output sample at which that revision took over.
    pub revision_start: u64,
    /// Stretcher re-seeks so far (each a planner bug).
    pub resyncs: u64,
    /// Timelines discarded because the control thread sent them faster than the renderer took
    /// them.
    pub dropped_timelines: u64,
}

/// Control-thread handle.
pub struct Controller {
    timelines: rtrb::Producer<Box<PreparedTimeline>>,
    retired: rtrb::Consumer<Box<PreparedTimeline>>,
    shared: Arc<Shared>,
}

impl Controller {
    /// Sends a prepared timeline; the renderer installs it at the first block at or after its
    /// `start_sample`. Returns it back if the queue is full.
    pub fn send(&mut self, timeline: PreparedTimeline) -> Result<(), Box<PreparedTimeline>> {
        self.timelines
            .push(Box::new(timeline))
            .map_err(|e| match e {
                rtrb::PushError::Full(t) => t,
            })
    }

    /// Drops timelines the renderer has retired (the janitor's job). Returns how many.
    pub fn collect(&mut self) -> usize {
        let mut n = 0;
        while let Ok(old) = self.retired.pop() {
            drop(old);
            n += 1;
        }
        n
    }

    /// Current status.
    pub fn status(&self) -> LiveStatus {
        let s = &self.shared;
        LiveStatus {
            rendered: s.rendered.load(Ordering::Acquire),
            played: s.played.load(Ordering::Acquire),
            xruns: s.xruns.load(Ordering::Acquire),
            quiet_samples: s.quiet_run.load(Ordering::Acquire),
            revision: s.revision.load(Ordering::Acquire),
            revision_start: s.revision_start.load(Ordering::Acquire),
            resyncs: s.resyncs.load(Ordering::Acquire),
            dropped_timelines: s.dropped_timelines.load(Ordering::Acquire),
        }
    }
}

/// The render side. Owns the engine.
pub struct Renderer {
    engine: Engine,
    timelines: rtrb::Consumer<Box<PreparedTimeline>>,
    retired: rtrb::Producer<Box<PreparedTimeline>>,
    ring: rtrb::Producer<f32>,
    shared: Arc<Shared>,
    pending: Option<Box<PreparedTimeline>>,
    left: Vec<f32>,
    right: Vec<f32>,
    silence: f32,
    quiet_run: u64,
}

impl Renderer {
    /// Renders blocks while the ring has room for one. Returns the number rendered.
    /// Real-time safe: no allocation, locks or system calls.
    pub fn pump(&mut self) -> usize {
        let block = self.engine.block_frames();
        let mut n = 0;
        while self.ring.slots() >= 2 * block {
            self.take_timelines();
            self.engine.render_block(&mut self.left, &mut self.right);
            let mut peak = 0.0f32;
            if let Ok(mut chunk) = self.ring.write_chunk(2 * block) {
                let (a, b) = chunk.as_mut_slices();
                for (i, slot) in a.iter_mut().chain(b.iter_mut()).enumerate() {
                    let v = if i % 2 == 0 {
                        self.left[i / 2]
                    } else {
                        self.right[i / 2]
                    };
                    peak = peak.max(v.abs());
                    *slot = v;
                }
                chunk.commit_all();
            }
            if peak > self.silence {
                self.quiet_run = 0;
            } else {
                self.quiet_run += block as u64;
            }
            let s = &self.shared;
            s.rendered.store(self.engine.position(), Ordering::Release);
            s.block_peak.store(peak.to_bits(), Ordering::Release);
            s.quiet_run.store(self.quiet_run, Ordering::Release);
            s.resyncs
                .store(self.engine.stretcher_resyncs(), Ordering::Release);
            n += 1;
        }
        n
    }

    /// Takes queued timelines; installs the latest one whose start has come.
    fn take_timelines(&mut self) {
        while let Ok(next) = self.timelines.pop() {
            if let Some(older) = self.pending.replace(next) {
                self.retire(older);
                self.shared.dropped_timelines.fetch_add(1, Ordering::AcqRel);
            }
        }
        let due = self
            .pending
            .as_ref()
            .is_some_and(|p| p.timeline().start_sample <= self.engine.position());
        if due && let Some(next) = self.pending.take() {
            let revision = next.timeline().revision;
            if let Some(old) = self.engine.swap(next) {
                self.retire(old);
            }
            self.shared
                .revision_start
                .store(self.engine.position(), Ordering::Release);
            self.shared.revision.store(revision, Ordering::Release);
        }
    }

    fn retire(&mut self, old: Box<PreparedTimeline>) {
        // If the janitor queue is full the control thread has stopped collecting; keep the
        // object rather than drop it here (it is reclaimed when the renderer stops).
        if let Err(rtrb::PushError::Full(old)) = self.retired.push(old) {
            std::mem::forget(old);
        }
    }

    /// The render thread's loop: pump, sleep briefly when the ring is full, until `stop`.
    pub fn run(mut self, stop: &AtomicBool) {
        while !stop.load(Ordering::Acquire) {
            if self.pump() == 0 {
                std::thread::sleep(RENDER_IDLE);
            }
        }
    }
}

/// The device-callback side: copies interleaved stereo frames out of the ring.
pub struct RingSource {
    ring: rtrb::Consumer<f32>,
    shared: Arc<Shared>,
    gain: f32,
    step: f32,
    last: [f32; 2],
}

impl FrameSource for RingSource {
    fn fill(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        let available = self.ring.slots() / 2;
        let take = available.min(frames);
        let mut short = false;
        if let Ok(chunk) = self.ring.read_chunk(take * 2) {
            let (a, b) = chunk.as_slices();
            for (i, v) in a.iter().chain(b.iter()).enumerate() {
                let ch = i % 2;
                if ch == 0 {
                    self.gain = (self.gain + self.step).min(1.0);
                }
                self.last[ch] = *v;
                out[i] = *v * self.gain;
            }
            chunk.commit_all();
        }
        for frame in out[take * 2..].chunks_exact_mut(2) {
            short = true;
            self.gain = (self.gain - self.step).max(0.0);
            frame[0] = self.last[0] * self.gain;
            frame[1] = self.last[1] * self.gain;
        }
        if short {
            self.shared.xruns.fetch_add(1, Ordering::AcqRel);
        }
        self.shared
            .played
            .fetch_add(frames as u64, Ordering::AcqRel);
    }
}

/// Creates the three parts of a live engine.
pub fn live(cfg: &EngineConfig) -> (Controller, Renderer, RingSource) {
    let sr = f64::from(cfg.sample_rate_hz);
    let block = cfg.block_frames as usize;
    let ring_frames = ((cfg.lookahead_ms / 1e3 * sr) as usize).max(4 * block);
    let (ring_tx, ring_rx) = rtrb::RingBuffer::new(2 * ring_frames);
    let (tl_tx, tl_rx) = rtrb::RingBuffer::new(QUEUE_SLOTS);
    let (old_tx, old_rx) = rtrb::RingBuffer::new(QUEUE_SLOTS * 4);
    let shared = Arc::new(Shared::default());
    let silence = 10f32.powf(cfg.output.dead_air_threshold_dbfs as f32 / 20.0);
    let fade = (cfg.output.underrun_fade_ms / 1e3 * sr).max(1.0) as f32;
    let controller = Controller {
        timelines: tl_tx,
        retired: old_rx,
        shared: Arc::clone(&shared),
    };
    let renderer = Renderer {
        engine: Engine::new(cfg),
        timelines: tl_rx,
        retired: old_tx,
        ring: ring_tx,
        shared: Arc::clone(&shared),
        pending: None,
        left: vec![0.0; block],
        right: vec![0.0; block],
        silence,
        quiet_run: 0,
    };
    let source = RingSource {
        ring: ring_rx,
        shared,
        gain: 0.0,
        step: 1.0 / fade,
        last: [0.0; 2],
    };
    (controller, renderer, source)
}

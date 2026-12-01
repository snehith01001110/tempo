//! The timeline executor: decks, mix bus, master gain and limiter.

use dj_core::config::EngineConfig;
use dj_core::timeline::{Timeline, TimelineLimits};
use dj_dsp::{Limiter, Smoother};

use crate::EngineError;
use crate::deck::{Deck, ResolvedClip};
use crate::lanes::fill;
use crate::media::MediaLibrary;

/// Safety margin under the configured true-peak ceiling, absorbing interpolation error.
const LIMITER_MARGIN_DB: f64 = 0.1;

/// Executes timelines block by block. [`Engine::render_block`] does not allocate, lock or
/// drop heap data; everything it needs is prepared by [`Engine::install`].
pub struct Engine {
    cfg: EngineConfig,
    block: usize,
    decks: Vec<Deck>,
    timeline: Option<Timeline>,
    schedule: Vec<Vec<ResolvedClip>>,
    limiter: Limiter,
    master: Smoother,
    master_buf: Vec<f32>,
    bus_l: Vec<f32>,
    bus_r: Vec<f32>,
    position: u64,
}

impl Engine {
    /// An engine with `cfg.decks` decks, silent until a timeline is installed.
    pub fn new(cfg: &EngineConfig) -> Self {
        let block = cfg.block_frames as usize;
        let sr = f64::from(cfg.sample_rate_hz);
        Self {
            cfg: cfg.clone(),
            block,
            decks: (0..cfg.decks).map(|_| Deck::new(cfg, block)).collect(),
            timeline: None,
            schedule: vec![Vec::new(); usize::from(cfg.decks)],
            limiter: Limiter::new(
                cfg.gain.limiter_ceiling_dbtp,
                LIMITER_MARGIN_DB,
                cfg.gain.limiter_lookahead_ms,
                cfg.gain.limiter_release_ms,
                sr,
            ),
            master: Smoother::new(1.0, cfg.gain.param_slew_ms, sr),
            master_buf: vec![1.0; block],
            bus_l: vec![0.0; block],
            bus_r: vec![0.0; block],
            position: 0,
        }
    }

    /// Frames per block.
    pub fn block_frames(&self) -> usize {
        self.block
    }

    /// Next output sample to be rendered.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Output delay added by the limiter's look-ahead, in samples.
    pub fn latency(&self) -> usize {
        self.limiter.latency()
    }

    /// The installed timeline.
    pub fn timeline(&self) -> Option<&Timeline> {
        self.timeline.as_ref()
    }

    /// Validates `timeline`, resolves its media and makes it current at the next block. Returns
    /// the previous timeline so the caller (not the render thread) drops it. Decks keep their
    /// state when the new timeline continues the same track on the same deck.
    pub fn install(
        &mut self,
        timeline: Timeline,
        media: &MediaLibrary,
    ) -> Result<Option<Timeline>, EngineError> {
        let limits = TimelineLimits {
            decks: self.cfg.decks,
            ..TimelineLimits::default()
        };
        timeline.validate(&limits).map_err(EngineError::Timeline)?;
        if timeline.sample_rate_hz != self.cfg.sample_rate_hz {
            return Err(EngineError::SampleRate {
                timeline: timeline.sample_rate_hz,
                engine: self.cfg.sample_rate_hz,
            });
        }
        let mut schedule: Vec<Vec<ResolvedClip>> = vec![Vec::new(); usize::from(self.cfg.decks)];
        for (index, clip) in timeline.clips.iter().enumerate() {
            let track = media
                .get(&clip.media.track_id)
                .ok_or(EngineError::MissingMedia(clip.media.track_id))?;
            let (from, _) = clip.warp.span().unwrap_or((0, 0));
            schedule[usize::from(clip.deck)].push(ResolvedClip {
                index,
                track_id: clip.media.track_id,
                track,
                owned_from: from,
                owned_to: u64::MAX,
            });
        }
        for deck in &mut schedule {
            deck.sort_by_key(|c| c.owned_from);
            for i in 1..deck.len() {
                deck[i - 1].owned_to = deck[i].owned_from;
            }
        }
        self.schedule = schedule;
        Ok(self.timeline.replace(timeline))
    }

    /// Renders the next block into `out_l`/`out_r` (each `block_frames` long).
    pub fn render_block(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = self.block.min(out_l.len()).min(out_r.len());
        let t0 = self.position;
        self.bus_l[..n].fill(0.0);
        self.bus_r[..n].fill(0.0);
        if let Some(timeline) = &self.timeline {
            for (deck, clips) in self.decks.iter_mut().zip(&self.schedule) {
                // Split the block where clip ownership changes, so clips start sample-accurately.
                let mut start = 0usize;
                while start < n {
                    let t = t0 + start as u64;
                    let current = clips.iter().find(|c| c.owned_from <= t && t < c.owned_to);
                    let next_change = clips
                        .iter()
                        .map(|c| c.owned_from)
                        .filter(|&f| f > t && f < t0 + n as u64)
                        .min()
                        .map_or(n, |f| (f - t0) as usize);
                    let len = next_change - start;
                    let pair = current.map(|c| (c, &timeline.clips[c.index]));
                    deck.render(
                        pair,
                        &self.cfg,
                        t,
                        len,
                        &mut self.bus_l[start..start + len],
                        &mut self.bus_r[start..start + len],
                    );
                    start = next_change;
                }
            }
            fill(
                timeline.master.gain.as_ref(),
                1.0,
                t0,
                &mut self.master_buf[..n],
            );
        } else {
            self.master_buf[..n].fill(1.0);
        }
        self.master.run(&mut self.master_buf[..n]);
        for i in 0..n {
            self.bus_l[i] *= self.master_buf[i];
            self.bus_r[i] *= self.master_buf[i];
        }
        self.limiter
            .process(&mut self.bus_l[..n], &mut self.bus_r[..n]);
        out_l[..n].copy_from_slice(&self.bus_l[..n]);
        out_r[..n].copy_from_slice(&self.bus_r[..n]);
        self.position += n as u64;
    }

    /// Times a deck's stretcher re-seeked because the timeline's source position jumped
    /// (each one is a planner bug; the deck keeps playing).
    pub fn stretcher_resyncs(&self) -> u64 {
        self.decks.iter().map(Deck::resyncs).sum()
    }

    /// Smallest limiter gain since the last call (gain-reduction metering).
    pub fn take_limiter_min_gain(&mut self) -> f32 {
        self.limiter.take_min_gain()
    }
}

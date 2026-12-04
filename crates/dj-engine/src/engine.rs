//! The timeline executor: decks, mix bus, master gain and limiter.

use dj_core::config::EngineConfig;
use dj_core::timeline::{Timeline, TimelineLimits};
use dj_dsp::{Limiter, Reverb, Riser, Smoother};

use crate::EngineError;
use crate::deck::{Deck, DeckTiming, ResolvedClip, jump_table, varispeed_plan};
use crate::lanes::fill;
use crate::media::MediaLibrary;

/// Safety margin under the configured true-peak ceiling, absorbing interpolation error.
const LIMITER_MARGIN_DB: f64 = 0.1;

/// A timeline validated and resolved against loaded media: ready to be swapped into an
/// [`Engine`] without allocating. Holds the tracks it plays (shared), so dropping it may free
/// audio memory: do that off the real-time thread.
pub struct PreparedTimeline {
    timeline: Timeline,
    schedule: Vec<Vec<ResolvedClip>>,
}

impl PreparedTimeline {
    /// The timeline.
    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// The timeline, consuming the prepared form.
    pub fn into_timeline(self) -> Timeline {
        self.timeline
    }
}

impl std::fmt::Debug for PreparedTimeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedTimeline")
            .field("revision", &self.timeline.revision)
            .field("start_sample", &self.timeline.start_sample)
            .field("clips", &self.timeline.clips.len())
            .finish()
    }
}

/// Validates `timeline` for an engine configured by `cfg` and resolves its media. Allocates;
/// call it off the real-time thread.
pub fn prepare(
    cfg: &EngineConfig,
    timeline: Timeline,
    media: &MediaLibrary,
) -> Result<PreparedTimeline, EngineError> {
    let limits = TimelineLimits {
        decks: cfg.decks,
        ..TimelineLimits::default()
    };
    timeline.validate(&limits).map_err(EngineError::Timeline)?;
    if timeline.sample_rate_hz != cfg.sample_rate_hz {
        return Err(EngineError::SampleRate {
            timeline: timeline.sample_rate_hz,
            engine: cfg.sample_rate_hz,
        });
    }
    let mut schedule: Vec<Vec<ResolvedClip>> = vec![Vec::new(); usize::from(cfg.decks)];
    let xfade = cfg.stretch.jump_crossfade_ms / 1e3 * f64::from(cfg.sample_rate_hz);
    for (index, clip) in timeline.clips.iter().enumerate() {
        let track = media
            .get(&clip.media.track_id)
            .ok_or(EngineError::MissingMedia(clip.media.track_id))?;
        let (from, _) = clip.warp.span().unwrap_or((0, 0));
        let jumps = jump_table(&clip.warp, xfade);
        let varispeed = varispeed_plan(clip, &jumps);
        schedule[usize::from(clip.deck)].push(ResolvedClip {
            index,
            track_id: clip.media.track_id,
            stems: media.get_stems(&clip.media.track_id),
            track,
            owned_from: from,
            owned_to: u64::MAX,
            jumps,
            varispeed,
        });
    }
    for deck in &mut schedule {
        deck.sort_by_key(|c| c.owned_from);
        for i in 1..deck.len() {
            deck[i - 1].owned_to = deck[i].owned_from;
        }
    }
    Ok(PreparedTimeline { timeline, schedule })
}

/// Executes timelines block by block. [`Engine::render_block`] and [`Engine::swap`] do not
/// allocate, lock or drop heap data; everything they need comes from [`prepare`].
pub struct Engine {
    cfg: EngineConfig,
    block: usize,
    decks: Vec<Deck>,
    current: Option<Box<PreparedTimeline>>,
    limiter: Limiter,
    master: Smoother,
    master_buf: Vec<f32>,
    bus_l: Vec<f32>,
    bus_r: Vec<f32>,
    /// What the decks send to the reverb.
    send_l: Vec<f32>,
    send_r: Vec<f32>,
    reverb: Reverb,
    riser: Riser,
    /// Riser level and centre (log Hz), smoothed.
    riser_level: Smoother,
    riser_hz: Smoother,
    riser_buf: [Vec<f32>; 2],
    position: u64,
    /// The master limiter runs (always, live; an audit renders single tracks without it).
    limiter_on: bool,
}

impl Engine {
    /// An engine with `cfg.decks` decks, silent until a timeline is installed.
    pub fn new(cfg: &EngineConfig) -> Self {
        let block = cfg.block_frames as usize;
        let sr = f64::from(cfg.sample_rate_hz);
        Self {
            cfg: cfg.clone(),
            block,
            decks: (0..cfg.decks)
                .map(|i| {
                    let mut deck = Deck::new(cfg, block);
                    deck.set_stagger(usize::from(i), usize::from(cfg.decks));
                    deck
                })
                .collect(),
            current: None,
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
            send_l: vec![0.0; block],
            send_r: vec![0.0; block],
            reverb: Reverb::new(
                cfg.reverb.decay_s,
                cfg.reverb.damping_hz,
                cfg.reverb.highpass_hz,
                sr,
            ),
            riser: Riser::new(cfg.riser.q, sr),
            riser_level: Smoother::new(0.0, cfg.gain.param_slew_ms, sr),
            riser_hz: Smoother::new(1_000f32.ln(), cfg.gain.param_slew_ms, sr),
            riser_buf: [vec![0.0; block], vec![0.0; block]],
            position: 0,
            limiter_on: true,
        }
    }

    /// Starts rendering at output sample `position` instead of 0. Only before the first
    /// timeline is installed; later calls are ignored. Offline use: rendering one clip of a
    /// long set without rendering the silence before it.
    pub fn seek(&mut self, position: u64) {
        if self.current.is_none() {
            self.position = position;
        }
    }

    /// Turns the master limiter off (or on again). Offline use only: an audit measures single
    /// tracks before the limiter. With the limiter off, [`Engine::latency`] is 0.
    pub fn set_limiter(&mut self, on: bool) {
        self.limiter_on = on;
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
        if self.limiter_on {
            self.limiter.latency()
        } else {
            0
        }
    }

    /// The installed timeline.
    pub fn timeline(&self) -> Option<&Timeline> {
        self.current.as_ref().map(|p| &p.timeline)
    }

    /// Makes `next` current from the next block and returns the previous one, which the caller
    /// must hand to a non-real-time thread to drop. Real-time safe. Decks keep their state
    /// where the new timeline continues the same track on the same deck.
    pub fn swap(&mut self, next: Box<PreparedTimeline>) -> Option<Box<PreparedTimeline>> {
        self.current.replace(next)
    }

    /// [`prepare`] and [`Engine::swap`] in one call, for offline use. Returns the previous
    /// timeline.
    pub fn install(
        &mut self,
        timeline: Timeline,
        media: &MediaLibrary,
    ) -> Result<Option<Timeline>, EngineError> {
        let prepared = prepare(&self.cfg, timeline, media)?;
        Ok(self.swap(Box::new(prepared)).map(|old| old.into_timeline()))
    }

    /// Renders the next block into `out_l`/`out_r` (each `block_frames` long).
    pub fn render_block(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        self.render_block_with(out_l, out_r, None);
    }

    /// [`Engine::render_block`], also writing each deck's own post-fader signal (with its echo
    /// return; without the shared reverb bus and the riser, which only the mix has) into
    /// `taps[deck]` before the decks are summed: the song a deck plays, alone, as the mix hears
    /// it (TX-04's audition measures a candidate in one pass this way).
    /// Offline use: `taps` holds a `(left, right)` pair of at least `block_frames` per deck.
    /// The mix is then summed deck by deck from the taps, so it may differ from
    /// [`Engine::render_block`]'s in the last bit; it is the same every time.
    pub fn render_block_tapped(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        taps: &mut [(Vec<f32>, Vec<f32>)],
    ) {
        self.render_block_with(out_l, out_r, Some(taps));
    }

    fn render_block_with(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        mut taps: Option<&mut [(Vec<f32>, Vec<f32>)]>,
    ) {
        let n = self.block.min(out_l.len()).min(out_r.len());
        let t0 = self.position;
        for deck in &mut self.decks {
            deck.begin_block();
        }
        self.bus_l[..n].fill(0.0);
        self.bus_r[..n].fill(0.0);
        self.send_l[..n].fill(0.0);
        self.send_r[..n].fill(0.0);
        if let Some(t) = taps.as_deref_mut() {
            for (l, r) in t.iter_mut() {
                l[..n].fill(0.0);
                r[..n].fill(0.0);
            }
        }
        if let Some(current) = &self.current {
            let timeline = &current.timeline;
            // One deck engages its stretcher per block (see `Deck::set_may_engage`).
            let mut engaged = false;
            for (k, (deck, clips)) in self.decks.iter_mut().zip(&current.schedule).enumerate() {
                deck.set_may_engage(!engaged);
                let (out_dl, out_dr) = match taps.as_deref_mut().and_then(|t| t.get_mut(k)) {
                    Some((l, r)) => (&mut l[..n], &mut r[..n]),
                    None => (&mut self.bus_l[..n], &mut self.bus_r[..n]),
                };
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
                        (
                            &mut out_dl[start..start + len],
                            &mut out_dr[start..start + len],
                        ),
                        (
                            &mut self.send_l[start..start + len],
                            &mut self.send_r[start..start + len],
                        ),
                    );
                    start = next_change;
                }
                engaged |= deck.engaged_this_block();
            }
            if let Some(t) = taps.as_deref() {
                for (l, r) in t.iter() {
                    for i in 0..n {
                        self.bus_l[i] += l[i];
                        self.bus_r[i] += r[i];
                    }
                }
            }
            // The riser (ADR 0025): band-passed noise, before the master gain.
            if let (Some(level), Some(hz)) =
                (&timeline.master.riser_level, &timeline.master.riser_hz)
            {
                let [lb, hb] = &mut self.riser_buf;
                fill(Some(level), 0.0, t0, &mut lb[..n]);
                self.riser_level.run(&mut lb[..n]);
                fill(Some(hz), 1_000.0, t0, &mut hb[..n]);
                for v in hb[..n].iter_mut() {
                    *v = v.max(1.0).ln();
                }
                self.riser_hz.run(&mut hb[..n]);
                for v in hb[..n].iter_mut() {
                    *v = v.exp();
                }
                if lb[..n].iter().any(|&v| v != 0.0) {
                    self.riser.process(
                        t0,
                        &lb[..n],
                        &hb[..n],
                        &mut self.bus_l[..n],
                        &mut self.bus_r[..n],
                    );
                }
            } else {
                self.riser_level.set(0.0);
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
        // The reverb bus (ADR 0025): asleep, it costs a scan of the sends.
        self.reverb.process(
            &self.send_l[..n],
            &self.send_r[..n],
            &mut self.bus_l[..n],
            &mut self.bus_r[..n],
        );
        self.master.run(&mut self.master_buf[..n]);
        for i in 0..n {
            self.bus_l[i] *= self.master_buf[i];
            self.bus_r[i] *= self.master_buf[i];
        }
        if self.limiter_on {
            self.limiter
                .process(&mut self.bus_l[..n], &mut self.bus_r[..n]);
        }
        out_l[..n].copy_from_slice(&self.bus_l[..n]);
        out_r[..n].copy_from_slice(&self.bus_r[..n]);
        self.position += n as u64;
    }

    /// Times a deck's stretcher re-seeked because the timeline's source position jumped
    /// (each one is a planner bug; the deck keeps playing).
    pub fn stretcher_resyncs(&self) -> u64 {
        self.decks.iter().map(Deck::resyncs).sum()
    }

    /// Where the last block's time went, deck by deck (diagnostics for `dj bench engine`).
    pub fn deck_timings(&self) -> impl Iterator<Item = DeckTiming> + '_ {
        self.decks.iter().map(Deck::timing)
    }

    /// Smallest limiter gain since the last call (gain-reduction metering).
    pub fn take_limiter_min_gain(&mut self) -> f32 {
        self.limiter.take_min_gain()
    }
}

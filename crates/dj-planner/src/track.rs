//! The planner's view of a track: analysis plus what the planner derives from it.

use std::sync::Arc;

use dj_core::analysis::{
    BeatGrid, MixCapability, MixMap, Section, SectionRole, TrackAnalysis, TrackSummary,
};
use dj_core::config::{ConfidenceConfig, EngineConfig, GainConfig};
use dj_core::ids::TrackId;
use dj_core::music::Key;

/// Reads a track's full analysis when the planner needs it (PF-06, ADR 0054): the library
/// keeps every track's [`TrackSummary`] in memory and its analysis on disk.
///
/// A source gives the same analysis for a track every time it is asked during a set (what
/// the set start decided, such as where its activity comes from, holds), so the planner may
/// drop an analysis and read it again without changing what it plans.
pub trait AnalysisSource: Send + Sync + std::fmt::Debug {
    /// The analysis of `id` as the set uses it, with its vocal lines where a source knows
    /// them; `None` when it cannot be read.
    fn load(&self, id: TrackId) -> Option<Loaded>;
}

/// A track's full analysis, as loaded.
#[derive(Clone, Debug)]
pub struct Loaded {
    /// The analysis.
    pub analysis: Arc<TrackAnalysis>,
    /// Its vocal lines (start, end, seconds of the track), in time order, where an activity
    /// source knows the vocals; `None` is unknown.
    pub vocal_lines: Option<Arc<[(f64, f64)]>>,
}

/// Where a track's analysis is.
#[derive(Clone, Debug)]
enum Detail {
    /// Analysis failed for good.
    None,
    /// Held in memory.
    Held(Arc<TrackAnalysis>),
    /// Read through a source when needed.
    Stored(Arc<dyn AnalysisSource>),
}

/// A track the planner may use.
#[derive(Clone, Debug)]
pub struct PlanTrack {
    /// Identity.
    pub id: TrackId,
    /// Decoded length in seconds (known from loading even when analysis failed).
    pub duration_s: f64,
    /// Separated stems are available for playback: blends hand vocals over through stem
    /// lanes (ADR 0017).
    pub has_stems: bool,
    /// Its vocal lines (start, end, seconds of the track), in time order, where an activity
    /// source knows the vocals (AN-03, ST-06): the lines the scorecard's S6 and S11 judge.
    /// `None` is unknown; empty is a song known not to sing. The planner leaves and enters
    /// around them (TX-05). For a track whose analysis is held; a stored track's come with
    /// its analysis ([`PlanTrack::load`]).
    pub vocal_lines: Option<Arc<[(f64, f64)]>>,
    /// What every choice reads of the analysis; `None` when analysis failed.
    summary: Option<Arc<TrackSummary>>,
    /// The analysis itself.
    detail: Detail,
}

impl PlanTrack {
    /// A track whose analysis is held in memory (`None`: analysis failed for good; the track
    /// is still playable with a plain crossfade).
    pub fn new(id: TrackId, analysis: Option<Arc<TrackAnalysis>>, duration_s: f64) -> Self {
        Self {
            id,
            duration_s,
            has_stems: false,
            vocal_lines: None,
            summary: analysis.as_deref().map(|a| Arc::new(TrackSummary::of(a))),
            detail: analysis.map_or(Detail::None, Detail::Held),
        }
    }

    /// A track whose analysis stays in the library: `summary` is kept, the analysis read from
    /// `source` when the planner needs it (PF-06).
    pub fn stored(
        id: TrackId,
        summary: TrackSummary,
        duration_s: f64,
        source: Arc<dyn AnalysisSource>,
    ) -> Self {
        Self {
            id,
            duration_s,
            has_stems: false,
            vocal_lines: None,
            summary: Some(Arc::new(summary)),
            detail: Detail::Stored(source),
        }
    }

    /// What every choice reads of its analysis; `None` when analysis failed.
    pub fn summary(&self) -> Option<&TrackSummary> {
        self.summary.as_deref()
    }

    /// Whether its analysis stays in the library until needed ([`PlanTrack::stored`]).
    pub fn is_stored(&self) -> bool {
        matches!(self.detail, Detail::Stored(_))
    }

    /// Its analysis: held, or read now (`None` when analysis failed or cannot be read).
    pub fn analysis(&self) -> Option<Arc<TrackAnalysis>> {
        match &self.detail {
            Detail::None => None,
            Detail::Held(a) => Some(Arc::clone(a)),
            Detail::Stored(s) => s.load(self.id).map(|l| l.analysis),
        }
    }

    /// Its analysis with its vocal lines: held, or read now.
    pub fn load(&self) -> Option<Loaded> {
        match &self.detail {
            Detail::None => None,
            Detail::Held(a) => Some(Loaded {
                analysis: Arc::clone(a),
                vocal_lines: self.vocal_lines.clone(),
            }),
            Detail::Stored(s) => s.load(self.id),
        }
    }

    /// Changes its held analysis with `f` (filling its activity, AN-03), its summary with it;
    /// does nothing for a stored track or one without analysis.
    pub fn update_held(&mut self, f: impl FnOnce(&mut TrackAnalysis)) {
        if let Detail::Held(a) = &mut self.detail {
            let a = Arc::make_mut(a);
            f(a);
            self.summary = Some(Arc::new(TrackSummary::of(a)));
        }
    }

    /// The artist tag, used for artist separation.
    pub fn artist(&self) -> Option<&str> {
        self.summary()?.artist.as_deref()
    }

    /// Where the track's audio ends, in seconds of the track: the analysed audible end, or its
    /// length when analysis failed.
    pub fn audible_end_s(&self) -> f64 {
        self.summary()
            .map_or(self.duration_s, |a| a.bounds.end_s.min(self.duration_s))
    }
}

/// What the planner keeps of every track (PF-06): its summary and what it derives from it,
/// enough to choose candidates; the rest is in [`Prepared`], made when a choice looks closer.
#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) track: PlanTrack,
    pub(crate) capability: MixCapability,
    /// Loudness normalization gain, in dB.
    trim_db: f32,
    /// Its energy in the set, 0..1 (TX-10, [`set_energies`]); the analysis' own number until
    /// ranked.
    energy: f64,
}

impl Entry {
    pub(crate) fn new(track: PlanTrack, confidence: &ConfidenceConfig, gain: &GainConfig) -> Self {
        let s = track.summary();
        Self {
            capability: capability_of(s, confidence),
            trim_db: trim_db(s.map(|s| s.integrated_lufs), gain),
            energy: s.map_or(0.5, |s| f64::from(s.energy)),
            track,
        }
    }

    pub(crate) fn id(&self) -> TrackId {
        self.track.id
    }

    /// Audible extent in seconds.
    pub(crate) fn audible(&self) -> (f64, f64) {
        match self.track.summary() {
            Some(s) => (s.bounds.start_s, s.bounds.end_s.min(self.track.duration_s)),
            None => (0.0, self.track.duration_s),
        }
    }

    /// Global tempo, if there is a grid.
    pub(crate) fn bpm(&self) -> Option<f64> {
        self.track.summary()?.bpm
    }

    /// Key and confidence, when the track is tonal.
    pub(crate) fn key(&self) -> Option<(Key, f32)> {
        let s = self.track.summary()?;
        s.key.key.map(|k| (k, s.key.confidence))
    }

    /// Body level after loudness normalization, LUFS (from the mix map).
    pub(crate) fn body_db(&self) -> Option<f64> {
        self.track
            .summary()?
            .body_lufs
            .map(|b| f64::from(b) + f64::from(self.trim_db))
    }

    /// Track energy in the set, 0..1 (0.5 when unknown).
    pub(crate) fn energy(&self) -> f64 {
        self.energy
    }
}

/// A track prepared for planning: its analysis and lookups computed once, made from its
/// [`Entry`] when a choice looks at it closely, and kept in the planner's cache (PF-06).
#[derive(Clone, Debug)]
pub(crate) struct Prepared {
    pub(crate) track: PlanTrack,
    pub(crate) capability: MixCapability,
    /// The analysis (`None`: failed for good, or it could not be read).
    analysis: Option<Arc<TrackAnalysis>>,
    /// Its vocal lines, where known.
    vocal_lines: Option<Arc<[(f64, f64)]>>,
    /// `(bar, beat index of its downbeat)`, in bar order.
    downbeats: Vec<(i32, usize)>,
    /// Phrase-start bars, ascending.
    pub(crate) phrase_starts: Vec<i32>,
    /// Loudness normalization gain, in dB.
    pub(crate) trim_db: f32,
    /// Loudness every track is normalized to, in LUFS.
    target_lufs: f64,
    /// The 70th percentile of its short-term loudness before normalization, LUFS: the body
    /// level as the scorecard measures it (S3, S4, S16).
    short_term_body: Option<f64>,
    /// The engine's reverb decay, seconds: how long a reverb wash's tail rings (TX-09).
    reverb_decay_s: f64,
    /// Its energy in the set, 0..1: where it ranks in the library by its sound character
    /// (TX-10, [`set_energies`]).
    energy: f64,
    /// Per beat of the mix map, each band's share of its power ([`Self::band_shares_at`]).
    /// Made once (PF-06): prediction asks for them at every step.
    band_shares: Vec<Option<[f64; 3]>>,
    /// Per 100 ms block, its power after loudness normalization ([`Self::block_power`]).
    block_power: Vec<f64>,
}

impl Prepared {
    /// `entry` with its analysis `loaded` (`None`: it has none, or it could not be read; the
    /// track is then planned as one whose analysis failed).
    pub(crate) fn new(
        entry: &Entry,
        loaded: Option<Loaded>,
        engine: &EngineConfig,
        phrase_bars: u32,
    ) -> Self {
        let (analysis, vocal_lines) = match loaded {
            Some(l) => (Some(l.analysis), l.vocal_lines),
            None => (None, None),
        };
        let (downbeats, phrase_starts) = match analysis.as_deref() {
            Some(a) => downbeats_and_phrases(a, phrase_bars),
            None => (Vec::new(), Vec::new()),
        };
        let short_term_body = analysis.as_deref().and_then(|a| {
            // As the audit: values above its −70 LUFS floor.
            let mut v: Vec<f32> = a
                .loudness
                .short_term_lufs
                .iter()
                .copied()
                .filter(|x| *x > -69.5)
                .collect();
            v.sort_by(f32::total_cmp);
            let i = ((v.len().checked_sub(1)?) as f64 * 0.7).round() as usize;
            v.get(i).map(|x| f64::from(*x))
        });
        let band_shares = analysis
            .as_deref()
            .and_then(|a| a.mix_map.as_ref())
            .map(|m| {
                m.beat_band_lufs
                    .iter()
                    .map(|levels| {
                        let p = levels.map(|l| 10f64.powf(f64::from(l) / 10.0));
                        let sum: f64 = p.iter().sum();
                        (sum > 0.0).then(|| p.map(|x| x / sum))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let block_power = analysis
            .as_deref()
            .map(|a| {
                a.loudness
                    .block_lufs
                    .iter()
                    .map(|v| 10f64.powf((f64::from(*v) + f64::from(entry.trim_db)) / 10.0))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            band_shares,
            block_power,
            capability: if analysis.is_some() {
                entry.capability
            } else {
                MixCapability::PlainCrossfadeOnly
            },
            analysis,
            vocal_lines,
            downbeats,
            phrase_starts,
            trim_db: entry.trim_db,
            target_lufs: engine.gain.target_loudness_lufs,
            short_term_body,
            reverb_decay_s: engine.reverb.decay_s,
            energy: entry.energy,
            track: entry.track.clone(),
        }
    }

    /// The engine's reverb decay, seconds (a reverb wash's tail, TX-09).
    pub(crate) fn reverb_decay_s(&self) -> f64 {
        self.reverb_decay_s
    }

    pub(crate) fn id(&self) -> TrackId {
        self.track.id
    }

    pub(crate) fn analysis(&self) -> Option<&TrackAnalysis> {
        self.analysis.as_deref()
    }

    pub(crate) fn grid(&self) -> Option<&BeatGrid> {
        self.analysis()?.grid.as_ref()
    }

    /// Global tempo, if there is a grid.
    pub(crate) fn bpm(&self) -> Option<f64> {
        self.grid().map(|g| g.tempo.bpm)
    }

    /// Seconds per beat at the global tempo.
    pub(crate) fn beat_period(&self) -> Option<f64> {
        self.bpm().filter(|b| *b > 0.0).map(|b| 60.0 / b)
    }

    /// Audible extent in seconds.
    pub(crate) fn audible(&self) -> (f64, f64) {
        match self.analysis() {
            Some(a) => (a.bounds.start_s, a.bounds.end_s.min(self.track.duration_s)),
            None => (0.0, self.track.duration_s),
        }
    }

    /// Short-term loudness (3 s window centred on `t`) after loudness normalization, in LUFS.
    /// The normalization target when unknown.
    pub(crate) fn level_db(&self, t: f64) -> f64 {
        let Some(l) = self.analysis().map(|a| &a.loudness) else {
            return self.target_lufs;
        };
        let n = l.short_term_lufs.len();
        if n == 0 || l.short_term_hop_s <= 0.0 {
            return self.target_lufs;
        }
        // Entry i covers the 3 s ending at (i + 1) × hop.
        let i = (((t + 1.5) / l.short_term_hop_s).round() as i64 - 1).clamp(0, n as i64 - 1);
        f64::from(l.short_term_lufs[i as usize]) + f64::from(self.trim_db)
    }

    /// The mix map, when analysis made one.
    pub(crate) fn mix_map(&self) -> Option<&MixMap> {
        self.analysis()?.mix_map.as_ref()
    }

    /// Level over `[t0, t1)` relative to the track's body level, LU (power mean of the beats
    /// there; 0 is body level, negative quieter). `None` without a mix map or beats there.
    pub(crate) fn level_lu(&self, t0: f64, t1: f64) -> Option<f64> {
        let map = self.mix_map()?;
        let grid = self.grid()?;
        let (mut sum, mut n) = (0.0f64, 0usize);
        for (b, l) in grid.beats.iter().zip(&map.beat_lufs) {
            if b.time_s >= t0 && b.time_s < t1 {
                sum += 10f64.powf(f64::from(*l) / 10.0);
                n += 1;
            }
        }
        (n > 0).then(|| 10.0 * (sum / n as f64).max(1e-7).log10() - f64::from(map.body_lufs))
    }

    /// Momentary loudness (the 400 ms ending at `t`) after loudness normalization, LUFS.
    /// `None` without momentary loudness or outside the track.
    pub(crate) fn momentary_db(&self, t: f64) -> Option<f64> {
        let l = &self.analysis()?.loudness;
        if l.momentary_lufs.is_empty() || l.momentary_hop_s <= 0.0 || t < 0.0 {
            return None;
        }
        // Value k covers the 400 ms ending at (k + 1) hops.
        let k = (t / l.momentary_hop_s).round() as i64 - 1;
        let v = l.momentary_lufs.get(usize::try_from(k).ok()?)?;
        Some(f64::from(*v) + f64::from(self.trim_db))
    }

    /// Power of the 100 ms block containing `t` after loudness normalization (`10^(L/10)` of
    /// its LUFS). `None` without block loudness or outside the track.
    pub(crate) fn block_power(&self, t: f64) -> Option<f64> {
        let l = &self.analysis()?.loudness;
        if self.block_power.is_empty() || l.momentary_hop_s <= 0.0 || t < 0.0 {
            return None;
        }
        let k = (t / l.momentary_hop_s).floor() as usize;
        self.block_power.get(k).copied()
    }

    /// Index of the grid beat sounding at `t` (the last one starting at or before it).
    fn beat_at(&self, t: f64) -> Option<usize> {
        let beats = &self.grid()?.beats;
        beats.partition_point(|b| b.time_s <= t).checked_sub(1)
    }

    /// Power of each EQ band (low, mid, high) in the beat sounding at `t`, as shares of their
    /// sum (AN-01). `None` without band levels there.
    pub(crate) fn band_shares_at(&self, t: f64) -> Option<[f64; 3]> {
        *self.band_shares.get(self.beat_at(t)?)?
    }

    /// Level below 150 Hz in the beat sounding at `t`, relative to the track's body bass level,
    /// dB. `None` without a mix map or a beat there.
    pub(crate) fn bass_db_at(&self, t: f64) -> Option<f64> {
        let i = self.beat_at(t)?;
        self.mix_map()?.beat_bass_db.get(i).map(|v| f64::from(*v))
    }

    /// Whether the analysis has 100 ms block loudness.
    pub(crate) fn has_blocks(&self) -> bool {
        self.analysis()
            .is_some_and(|a| !a.loudness.block_lufs.is_empty())
    }

    /// Body level after loudness normalization as the scorecard measures it (70th percentile
    /// of short-term loudness), LUFS.
    pub(crate) fn scorecard_body_db(&self) -> Option<f64> {
        self.short_term_body.map(|b| b + f64::from(self.trim_db))
    }

    /// Body level after loudness normalization, LUFS (from the mix map).
    pub(crate) fn body_db(&self) -> Option<f64> {
        self.mix_map()
            .map(|m| f64::from(m.body_lufs) + f64::from(self.trim_db))
    }

    /// The (fractional) beat index at time `t`: the inverse of [`Self::beat_time`].
    pub(crate) fn beat_index_at(&self, t: f64) -> Option<f64> {
        let grid = self.grid()?;
        let beats = &grid.beats;
        let period = self.beat_period()?;
        let last = beats.len().checked_sub(1)?;
        if t <= beats[0].time_s {
            return Some((t - beats[0].time_s) / period);
        }
        if t >= beats[last].time_s {
            return Some(last as f64 + (t - beats[last].time_s) / period);
        }
        let i = beats.partition_point(|b| b.time_s <= t).saturating_sub(1);
        let span = (beats[i + 1].time_s - beats[i].time_s).max(1e-9);
        Some(i as f64 + (t - beats[i].time_s) / span)
    }

    /// Track energy in the set, 0..1 (0.5 when unknown): its rank in the library by sound
    /// character (TX-10).
    pub(crate) fn energy(&self) -> f64 {
        self.energy
    }

    /// Key and confidence, when the track is tonal.
    pub(crate) fn key(&self) -> Option<(Key, f32)> {
        let a = self.analysis()?;
        a.key.key.map(|k| (k, a.key.confidence))
    }

    /// Beat index of the downbeat of `bar`.
    pub(crate) fn downbeat_index(&self, bar: i32) -> Option<usize> {
        self.downbeats
            .binary_search_by_key(&bar, |&(b, _)| b)
            .ok()
            .map(|i| self.downbeats[i].1)
    }

    /// Time of the downbeat of `bar`.
    pub(crate) fn bar_time(&self, bar: i32) -> Option<f64> {
        let i = self.downbeat_index(bar)?;
        Some(self.grid()?.beats[i].time_s)
    }

    /// Time of (fractional) beat index `j`, extrapolated at the global tempo beyond the grid.
    pub(crate) fn beat_time(&self, j: f64) -> Option<f64> {
        let grid = self.grid()?;
        let beats = &grid.beats;
        let period = self.beat_period()?;
        let last = beats.len().checked_sub(1)?;
        if j <= 0.0 {
            return Some(beats[0].time_s + j * period);
        }
        if j >= last as f64 {
            return Some(beats[last].time_s + (j - last as f64) * period);
        }
        let i = j.floor() as usize;
        let frac = j - i as f64;
        Some(beats[i].time_s + (beats[i + 1].time_s - beats[i].time_s) * frac)
    }

    /// Number of beats in the grid.
    pub(crate) fn beat_count(&self) -> usize {
        self.grid().map_or(0, |g| g.beats.len())
    }

    /// Whether `bar` starts a phrase.
    pub(crate) fn is_phrase_start(&self, bar: i32) -> bool {
        self.phrase_starts.binary_search(&bar).is_ok()
    }

    /// The section playing at time `t`.
    pub(crate) fn section_at(&self, t: f64) -> Option<&Section> {
        let a = self.analysis()?;
        a.sections
            .iter()
            .find(|s| t >= s.start_s - 1e-6 && t < s.end_s)
            .or_else(|| a.sections.last().filter(|s| t >= s.end_s))
    }

    /// Vocal activity of the section at `t`, when stems have provided it.
    pub(crate) fn vocal_at(&self, t: f64) -> Option<f32> {
        self.section_at(t)?.vocal_activity
    }

    /// Whether stems are available for playback.
    pub(crate) fn has_stems(&self) -> bool {
        self.track.has_stems
    }

    /// Its vocal lines (track seconds), when known.
    pub(crate) fn vocal_lines(&self) -> Option<&[(f64, f64)]> {
        self.vocal_lines.as_deref()
    }

    /// Whether a vocal line sings at track time `t`; `None` when the vocals are unknown.
    pub(crate) fn singing(&self, t: f64) -> Option<bool> {
        let lines = self.vocal_lines()?;
        Some(lines.iter().any(|&(s, e)| s <= t && t < e))
    }

    /// Whether the planner's TX-05 rules for leaving and entering apply to this song: they are
    /// on and its analysis knows something they read (its vocal lines, its hook, or a musical
    /// event); else it is left and entered as before (ADR 0050).
    pub(crate) fn dj_points(&self, cfg: &dj_core::config::PointsConfig) -> bool {
        cfg.enabled
            && (self.vocal_lines().is_some()
                || self
                    .analysis()
                    .is_some_and(|a| a.hook.is_some() || !a.events.is_empty()))
    }

    /// The hook's occurrences, in time order (empty without a hook).
    pub(crate) fn hook_occurrences(&self) -> &[dj_core::analysis::BarSpan] {
        self.analysis()
            .and_then(|a| a.hook.as_ref())
            .map_or(&[], |h| h.occurrences.as_slice())
    }

    /// The musical events of the analysis (AN-02).
    pub(crate) fn events(&self) -> &[dj_core::analysis::MusicalEvent] {
        self.analysis().map_or(&[], |a| a.events.as_slice())
    }

    /// Whether the section at `t` is part of the track's body (not intro or outro).
    pub(crate) fn is_body(&self, t: f64) -> bool {
        self.section_at(t)
            .is_some_and(|s| matches!(s.role, SectionRole::Low | SectionRole::High))
    }

    /// End of the beatless stretch starting at `t` (sections without a steady beat), if `t` is
    /// in one.
    pub(crate) fn beatless_until(&self, t: f64) -> Option<f64> {
        let a = self.analysis()?;
        let mut end = None;
        for s in &a.sections {
            if s.end_s <= t + 1e-6 {
                continue;
            }
            if s.has_beat {
                break;
            }
            if s.start_s > t + 1e-6 && end.is_none() {
                break;
            }
            end = Some(s.end_s);
        }
        end
    }
}

/// What a track may be used for, from its analysis' summary and the confidence thresholds.
pub fn capability_of(s: Option<&TrackSummary>, cfg: &ConfidenceConfig) -> MixCapability {
    let Some(s) = s else {
        return MixCapability::PlainCrossfadeOnly;
    };
    match (s.grid_stability, s.meter_confidence) {
        (Some(stability), Some(meter))
            if stability >= cfg.min_grid_stability_for_sync
                && meter >= cfg.min_meter_confidence_for_sync =>
        {
            MixCapability::Full
        }
        _ => MixCapability::UnsyncedOnly,
    }
}

/// A track's phrase starts (bars) as the planner uses them: every section start and every
/// `phrase_bars` bars inside a section, where the grid has that downbeat. Empty without a grid.
pub fn phrase_starts_of(a: &TrackAnalysis, phrase_bars: u32) -> Vec<i32> {
    downbeats_and_phrases(a, phrase_bars).1
}

/// The grid's downbeats `(bar, beat index)` in bar order, and the phrase starts.
fn downbeats_and_phrases(a: &TrackAnalysis, phrase_bars: u32) -> (Vec<(i32, usize)>, Vec<i32>) {
    match &a.grid {
        Some(grid) => {
            let downbeats: Vec<(i32, usize)> = grid
                .beats
                .iter()
                .enumerate()
                .filter(|(_, b)| b.beat_in_bar == 1)
                .map(|(i, b)| (b.bar, i))
                .collect();
            let starts = phrase_starts(&a.sections, &downbeats, phrase_bars);
            (downbeats, starts)
        }
        None => (Vec::new(), Vec::new()),
    }
}

/// Phrase starts: every section start, and every `phrase_bars` bars inside a section, where the
/// grid has that downbeat.
fn phrase_starts(sections: &[Section], downbeats: &[(i32, usize)], phrase_bars: u32) -> Vec<i32> {
    let has = |bar: i32| downbeats.binary_search_by_key(&bar, |&(b, _)| b).is_ok();
    let mut out = Vec::new();
    for s in sections {
        let mut offset = 0;
        while offset < s.bars {
            let bar = s.start_bar + offset as i32;
            if has(bar) {
                out.push(bar);
            }
            offset += phrase_bars.max(1);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Gain that brings a track of integrated loudness `lufs` to the target loudness, capped at
/// the configured boost.
fn trim_db(lufs: Option<f64>, gain: &GainConfig) -> f32 {
    let Some(lufs) = lufs else {
        return 0.0;
    };
    if !lufs.is_finite() {
        return 0.0;
    }
    (gain.target_loudness_lufs - lufs).clamp(-24.0, gain.max_track_gain_db) as f32
}

/// Each energy part's value (when known) and weight.
type EnergyParts = [(Option<f32>, f64); 5];

/// The parts of a song's sound character that make it feel energetic, each ranked across the
/// library, with their weights (TX-10): the analysis' overall energy, how dense and percussive
/// the drums are, the folded tempo and the low end's share.
fn energy_parts(s: &TrackSummary) -> EnergyParts {
    let [drums, percussive, tempo, low] = s.energy_parts;
    [
        (Some(s.energy), 2.0),
        (drums, 1.0),
        (percussive, 1.0),
        (tempo, 1.0),
        (low, 0.5),
    ]
}

/// Sets every track's energy in the set from its sound character (TX-10, AN-06): for each part
/// of [`energy_parts`], the track's rank among the tracks that have it (0 the lowest, 1 the
/// highest, ties sharing their mean rank), weighed together. A track without an analysis keeps
/// 0.5. Ranks spread the library over the whole scale, so the waves' targets are met by real
/// songs; the same library always gives the same energies.
pub(crate) fn set_energies(tracks: &mut [Entry]) {
    let parts: Vec<Option<EnergyParts>> = tracks
        .iter()
        .map(|t| t.track.summary().map(energy_parts))
        .collect();
    let mut sums = vec![(0.0f64, 0.0f64); tracks.len()];
    for k in 0..5 {
        let mut vals: Vec<(f32, usize)> = parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.as_ref().and_then(|p| p[k].0).map(|v| (v, i)))
            .filter(|(v, _)| v.is_finite())
            .collect();
        if vals.len() < 2 {
            continue;
        }
        vals.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        let n = vals.len();
        let mut j = 0;
        while j < n {
            let mut e = j;
            while e + 1 < n && vals[e + 1].0 == vals[j].0 {
                e += 1;
            }
            let rank = (j + e) as f64 / 2.0 / (n - 1) as f64;
            for &(_, i) in &vals[j..=e] {
                let w = parts[i].as_ref().map_or(0.0, |p| p[k].1);
                sums[i].0 += w * rank;
                sums[i].1 += w;
            }
            j = e + 1;
        }
    }
    for (t, (sum, weight)) in tracks.iter_mut().zip(sums) {
        if weight > 0.0 {
            t.energy = sum / weight;
        }
    }
}

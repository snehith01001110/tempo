//! The planner's view of a track: analysis plus what the planner derives from it.

use std::sync::Arc;

use dj_core::analysis::{BeatGrid, MixCapability, MixMap, Section, SectionRole, TrackAnalysis};
use dj_core::config::{ConfidenceConfig, EngineConfig, GainConfig};
use dj_core::ids::TrackId;
use dj_core::music::Key;

/// A track the planner may use.
#[derive(Clone, Debug)]
pub struct PlanTrack {
    /// Identity.
    pub id: TrackId,
    /// Analysis; `None` when analysis failed for good (the track is still playable with a plain
    /// crossfade).
    pub analysis: Option<Arc<TrackAnalysis>>,
    /// Decoded length in seconds (known from loading even when analysis failed).
    pub duration_s: f64,
    /// Separated stems are available for playback: blends hand vocals over through stem
    /// lanes (ADR 0017).
    pub has_stems: bool,
    /// Its vocal lines (start, end, seconds of the track), in time order, where an activity
    /// source knows the vocals (AN-03, ST-06): the lines the scorecard's S6 and S11 judge.
    /// `None` is unknown; empty is a song known not to sing. The planner leaves and enters
    /// around them (TX-05).
    pub vocal_lines: Option<Arc<[(f64, f64)]>>,
}

impl PlanTrack {
    /// The artist tag, used for artist separation.
    pub fn artist(&self) -> Option<&str> {
        self.analysis.as_ref()?.tags.artist.as_deref()
    }

    /// Where the track's audio ends, in seconds of the track: the analysed audible end, or its
    /// length when analysis failed.
    pub fn audible_end_s(&self) -> f64 {
        self.analysis
            .as_ref()
            .map_or(self.duration_s, |a| a.bounds.end_s.min(self.duration_s))
    }
}

/// A track prepared for planning: lookups computed once.
#[derive(Clone, Debug)]
pub(crate) struct Prepared {
    pub(crate) track: PlanTrack,
    pub(crate) capability: MixCapability,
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
    /// (TX-10, [`set_energies`]); the analysis' own number until ranked.
    energy: f64,
}

impl Prepared {
    pub(crate) fn new(
        track: PlanTrack,
        confidence: &ConfidenceConfig,
        engine: &EngineConfig,
        phrase_bars: u32,
    ) -> Self {
        let capability = capability(track.analysis.as_deref(), confidence);
        let (downbeats, phrase_starts) = match track.analysis.as_deref() {
            Some(a) => match &a.grid {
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
            },
            None => (Vec::new(), Vec::new()),
        };
        let trim_db = trim_db(track.analysis.as_deref(), &engine.gain);
        let short_term_body = track.analysis.as_deref().and_then(|a| {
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
        Self {
            capability,
            downbeats,
            phrase_starts,
            trim_db,
            target_lufs: engine.gain.target_loudness_lufs,
            short_term_body,
            reverb_decay_s: engine.reverb.decay_s,
            energy: track
                .analysis
                .as_deref()
                .map_or(0.5, |a| f64::from(a.energy)),
            track,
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
        self.track.analysis.as_deref()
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

    /// Loudness of the 100 ms block containing `t`, after loudness normalization, LUFS.
    /// `None` without block loudness or outside the track.
    pub(crate) fn block_db(&self, t: f64) -> Option<f64> {
        let l = &self.analysis()?.loudness;
        if l.block_lufs.is_empty() || l.momentary_hop_s <= 0.0 || t < 0.0 {
            return None;
        }
        let k = (t / l.momentary_hop_s).floor() as usize;
        let v = l.block_lufs.get(k)?;
        Some(f64::from(*v) + f64::from(self.trim_db))
    }

    /// Index of the grid beat sounding at `t` (the last one starting at or before it).
    fn beat_at(&self, t: f64) -> Option<usize> {
        let beats = &self.grid()?.beats;
        beats.partition_point(|b| b.time_s <= t).checked_sub(1)
    }

    /// Power of each EQ band (low, mid, high) in the beat sounding at `t`, as shares of their
    /// sum (AN-01). `None` without band levels there.
    pub(crate) fn band_shares_at(&self, t: f64) -> Option<[f64; 3]> {
        let levels = self.mix_map()?.beat_band_lufs.get(self.beat_at(t)?)?;
        let p = levels.map(|l| 10f64.powf(f64::from(l) / 10.0));
        let sum: f64 = p.iter().sum();
        (sum > 0.0).then(|| p.map(|x| x / sum))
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
        self.track.vocal_lines.as_deref()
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

/// What a track may be used for, from its analysis and the confidence thresholds.
pub(crate) fn capability(a: Option<&TrackAnalysis>, cfg: &ConfidenceConfig) -> MixCapability {
    let Some(a) = a else {
        return MixCapability::PlainCrossfadeOnly;
    };
    match &a.grid {
        Some(g)
            if g.grid_stability >= cfg.min_grid_stability_for_sync
                && g.meter_confidence >= cfg.min_meter_confidence_for_sync =>
        {
            MixCapability::Full
        }
        _ => MixCapability::UnsyncedOnly,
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

/// Gain that brings the track to the target loudness, capped at the configured boost.
fn trim_db(a: Option<&TrackAnalysis>, gain: &GainConfig) -> f32 {
    let Some(a) = a else {
        return 0.0;
    };
    let lufs = a.loudness.integrated_lufs;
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
fn energy_parts(a: &TrackAnalysis) -> EnergyParts {
    let c = a.character.as_ref();
    [
        (Some(a.energy), 2.0),
        (c.and_then(|c| c.drum_density), 1.0),
        (c.and_then(|c| c.percussive_share), 1.0),
        (c.and_then(|c| c.tempo_folded_bpm), 1.0),
        (c.and_then(|c| c.low_share), 0.5),
    ]
}

/// Sets every track's energy in the set from its sound character (TX-10, AN-06): for each part
/// of [`energy_parts`], the track's rank among the tracks that have it (0 the lowest, 1 the
/// highest, ties sharing their mean rank), weighed together. A track without an analysis keeps
/// 0.5. Ranks spread the library over the whole scale, so the waves' targets are met by real
/// songs; the same library always gives the same energies.
pub(crate) fn set_energies(tracks: &mut [Prepared]) {
    let parts: Vec<Option<EnergyParts>> = tracks
        .iter()
        .map(|t| t.analysis().map(energy_parts))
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

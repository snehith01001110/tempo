//! Choosing what plays next: pair costs, beam search, operator requests.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dj_core::analysis::MixCapability;
use dj_core::config::{Config, PlannerConfig, VarietyConfig};
use dj_core::ids::TrackId;
use dj_core::mashup::MashupFit;
use dj_core::transition::{TemplateKind, TransitionSpec};

use crate::PlanError;
use crate::harmony::{key_cost, shifted};
use crate::templates::{self, Choice, CostParts, PairInput};
use crate::tempo::match_tempo;
use crate::track::{Entry, PlanTrack, Prepared};

/// One planned step: a transition into a track.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// The incoming track.
    pub track: TrackId,
    /// How it is mixed in.
    pub transition: TransitionSpec,
    /// Pair cost of the step (lower is better).
    pub cost: f64,
    /// `cost` by part: why this step costs what it does (HU-04).
    pub parts: CostParts,
    /// The incoming track's time from which it is free (its entry is over).
    pub free_from_s: f64,
    /// Set when `skip` arrived while this transition was running: it finishes early.
    pub cut_short: Option<CutShort>,
}

/// The songs the planner compared for the next slot, best first by step cost (HU-04).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortlist {
    /// The candidates, best step cost first, at most `planner.sequencing.shortlist`.
    pub entries: Vec<ShortlistEntry>,
    /// Rank (from 0) of the chosen song by step cost among all compared; 0 when the cheapest
    /// step was chosen, more when what follows decided.
    pub chosen_rank: usize,
}

/// One song compared for the next slot.
#[derive(Clone, Debug, PartialEq)]
pub struct ShortlistEntry {
    /// The step into it.
    pub step: Step,
    /// Cost of the cheapest look-ahead path through it that survived the beam, if any.
    pub path_cost: Option<f64>,
    /// It is the one chosen.
    pub chosen: bool,
}

/// A running transition shortened by `skip`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CutShort {
    /// Output sample from which the transition finishes early.
    pub from_sample: u64,
    /// How long the remainder takes, in seconds.
    pub over_s: f64,
}

/// A whole set: the first track and every transition after it.
#[derive(Clone, Debug, PartialEq)]
pub struct SetPlan {
    /// The opening track.
    pub first: TrackId,
    /// Where the opening track starts, in seconds of its audio.
    pub first_start_s: f64,
    /// Fade-in of the opening track, in seconds (0 for a set that starts at a track's
    /// beginning; a resumed set fades in at the saved position).
    pub fade_in_s: f64,
    /// Transitions, in order.
    pub steps: Vec<Step>,
}

impl SetPlan {
    /// Tracks in play order.
    pub fn order(&self) -> Vec<TrackId> {
        std::iter::once(self.first)
            .chain(self.steps.iter().map(|s| s.track))
            .collect()
    }
}

/// An operator request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// This track is the very next one mixed in.
    PlayNext(TrackId),
    /// Reach this track within `within` tracks, through bridge tracks if the direct transition
    /// is poor.
    PlaySoon {
        /// The requested track.
        track: TrackId,
        /// Deadline in tracks: the track is among the next `within` tracks.
        within: u32,
    },
}

/// Adds `spec` to `recent`, keeping only as many as variety reads.
pub fn remember(recent: &mut Vec<RecentTechnique>, spec: &TransitionSpec, v: &VarietyConfig) {
    recent.push(RecentTechnique::of(spec));
    let extra = recent.len().saturating_sub(v.history());
    recent.drain(..extra);
}

/// A technique a recent transition used, as variety sees it (TX-03).
#[derive(
    Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema,
)]
pub struct RecentTechnique {
    /// Its family.
    pub family: TemplateKind,
    /// Its variant (`TransitionSpec::variant`).
    pub variant: String,
    /// It declared a moment.
    pub moment: bool,
}

impl RecentTechnique {
    /// What variety remembers of `spec`.
    pub fn of(spec: &TransitionSpec) -> Self {
        Self {
            family: spec.template,
            variant: spec.variant(),
            moment: spec.declarations().moment,
        }
    }
}

/// Whether `family` after `recent` plays one family a third time in a row (V2's run).
fn third_in_a_row(recent: &[RecentTechnique], family: TemplateKind) -> bool {
    let last_two: Vec<&RecentTechnique> = recent.iter().rev().take(2).collect();
    last_two.len() == 2 && last_two.iter().all(|r| r.family == family)
}

/// Whether `spec` after `recent` spends more than the moment budget (V4): a declared moment
/// counts 1, a tease and recall or a loop-in half (TX-08, `TemplateKind::moment_weight`).
/// Until a window's worth has played, the budget is the share of those played (with this
/// one): a set does not open on two moments, which would put a short set over its share
/// (TX-09).
fn over_budget(v: &VarietyConfig, recent: &[RecentTechnique], spec: &TransitionSpec) -> bool {
    let this = spec.template.moment_weight();
    if this <= 0.0 {
        return false;
    }
    let window = v.moment_window as usize;
    let span = window.min(recent.len() + 1);
    let budget = (v.moment_max_share * span as f64).floor();
    let used: f64 = recent
        .iter()
        .rev()
        .take(window.saturating_sub(1))
        .map(|r| {
            if r.moment {
                1.0
            } else {
                r.family.moment_weight()
            }
        })
        .sum();
    used + this > budget + 1e-9
}

/// Whether `family` after `recent` is over its share of the spread window, this transition
/// counted (TX-10's V1 term, `variety.spread_share`).
fn over_spread(v: &VarietyConfig, recent: &[RecentTechnique], family: TemplateKind) -> bool {
    let span = (v.spread_window as usize).max(1);
    let used = recent
        .iter()
        .rev()
        .take(span - 1)
        .filter(|r| r.family == family)
        .count();
    (used + 1) as f64 / span as f64 > v.spread_share + 1e-9
}

/// Whether `spec` is a reset (TX-09) while another played in the last `reset_window − 1`
/// transitions: at most one in `variety.reset_window`.
fn reset_too_soon(v: &VarietyConfig, recent: &[RecentTechnique], spec: &TransitionSpec) -> bool {
    spec.template == TemplateKind::Reset
        && recent
            .iter()
            .rev()
            .take(v.reset_window.saturating_sub(1) as usize)
            .any(|r| r.family == TemplateKind::Reset)
}

/// A set's seed from its opening track: near-equal choices are made by it (TX-03).
pub fn seed_of(first: TrackId) -> u64 {
    u64::from_str_radix(&first.0.to_hex()[..16], 16).unwrap_or(0)
}

/// Where a set stands.
#[derive(Clone, Debug, PartialEq)]
pub struct SetState {
    /// Tracks played so far, in order; the last one is playing now.
    pub history: Vec<TrackId>,
    /// Pitch shift of the current track.
    pub current_pitch: i8,
    /// Time of the current track from which it is free.
    pub current_free_from_s: f64,
    /// Expected number of tracks in the whole set (for the energy arc).
    pub set_length: usize,
    /// The techniques of the last transitions, oldest first (variety, TX-03); only the last
    /// `planner.variety.window` matter.
    pub recent: Vec<RecentTechnique>,
    /// The set's seed: near-equal options are chosen by it and the transition's position.
    pub seed: u64,
}

/// Memo key of a transition: A, B, A's pitch, A's free-from time (bits).
type PairKey = (usize, usize, i8, u64);

/// The set planner. Pure: the same tracks, configuration and state give the same plan.
#[derive(Debug)]
pub struct Planner {
    /// The configuration as written; `cfg` is it at the style (TX-10).
    base: PlannerConfig,
    /// The configuration as the planner plays it: `base` at its style.
    cfg: PlannerConfig,
    /// Every track's summary and what selection derives from it.
    tracks: Vec<Entry>,
    index: HashMap<TrackId, usize>,
    cache: RefCell<HashMap<PairKey, Vec<Choice>>>,
    /// The tracks a choice looked at closely, with their analyses (PF-06): at most
    /// [`PREPARED_CACHE_TRACKS`], the least recently used dropped first.
    prepared: RefCell<PreparedCache>,
    /// The engine configuration a track is prepared with.
    engine: dj_core::config::EngineConfig,
    /// Tracks that can no longer be played (their file went away): never chosen again.
    excluded: BTreeSet<usize>,
    /// Tracks the host vetoed (HU-06): not the planner's own choice while vetoed.
    avoided: BTreeSet<usize>,
    /// Tracks shorter than this (seconds of audio) are never chosen, only requested.
    min_track_s: f64,
    /// Every entry of the mashup map the planner was given (TX-07), by (vocal, music, the
    /// vocal's song leaves).
    mashups: std::collections::BTreeMap<(TrackId, TrackId, bool), MashupFit>,
    /// The engine has a deck for a tease (four or more, TX-08).
    teases: bool,
    /// The entries kept (the best `planner.mashup.partners` per song and role), by (outgoing,
    /// incoming) indices.
    pair_fits: HashMap<(usize, usize), Vec<MashupFit>>,
    /// What links read of every track (TX-11).
    links: crate::links::Library,
}

/// How many prepared tracks (each with its full analysis, about 100 KB) the planner keeps
/// (PF-06, ADR 0054): more than one choice looks at (the candidate pool, the beam's paths and
/// the songs playing), so a choice reads each analysis once. Dropping one changes nothing
/// that is planned: it is made again from the same analysis.
pub const PREPARED_CACHE_TRACKS: usize = 128;

/// Prepared tracks by index, with when each was last used.
#[derive(Debug, Default)]
struct PreparedCache {
    tracks: HashMap<usize, (Arc<Prepared>, u64)>,
    clock: u64,
}

#[derive(Clone, Debug)]
struct Node {
    last: usize,
    pitch: i8,
    free_from: f64,
    cost: f64,
    path: Vec<(usize, Choice, f64)>,
    /// Techniques of the transitions before the next one, oldest first.
    recent: Vec<RecentTechnique>,
}

impl Planner {
    /// Prepares `tracks` (sorted by id internally, so input order does not matter).
    pub fn new(mut tracks: Vec<PlanTrack>, config: &Config) -> Self {
        tracks.sort_by_key(|t| t.id);
        tracks.dedup_by_key(|t| t.id);
        let mut prepared: Vec<Entry> = tracks
            .into_iter()
            .map(|t| Entry::new(t, &config.planner.confidence, &config.engine.gain))
            .collect();
        crate::track::set_energies(&mut prepared);
        let index = prepared
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id(), i))
            .collect();
        let mut spans: Vec<f64> = prepared
            .iter()
            .map(|p| {
                let (start, end) = p.audible();
                end - start
            })
            .collect();
        spans.sort_by(f64::total_cmp);
        let median = spans.get(spans.len() / 2).copied().unwrap_or(0.0);
        let summaries: Vec<_> = prepared.iter().map(|p| p.track.summary()).collect();
        let links = crate::links::Library::of(&summaries, &config.planner.links);
        Self {
            min_track_s: (config.planner.sequencing.min_track_fraction * median)
                .min(config.planner.sequencing.min_track_max_s),
            base: config.planner.clone(),
            cfg: config.planner.styled(),
            tracks: prepared,
            index,
            cache: RefCell::new(HashMap::new()),
            prepared: RefCell::new(PreparedCache::default()),
            engine: config.engine.clone(),
            excluded: BTreeSet::new(),
            avoided: BTreeSet::new(),
            mashups: std::collections::BTreeMap::new(),
            teases: config.engine.decks >= 4,
            pair_fits: HashMap::new(),
            links,
        }
    }

    /// Adds entries of the mashup map (TX-07): an entry for a pair and role it already has
    /// replaces it. Entries for tracks it does not have are kept for when they join. The
    /// planner keeps the best `planner.mashup.partners` per song and role (by score, then by
    /// the other song's id), so the result does not depend on the order entries arrive in.
    pub fn add_mashups(&mut self, fits: &[MashupFit]) {
        if fits.is_empty() {
            return;
        }
        for f in fits {
            self.mashups.insert((f.vocal, f.music, f.vocal_leaves), *f);
        }
        self.keep_mashups();
    }

    /// The entries it keeps and plays from (the best per song and role), in a fixed order:
    /// what a planner of a few of its songs needs to plan their pairs as this one does.
    pub fn kept_mashups(&self) -> Vec<MashupFit> {
        let mut out: Vec<MashupFit> = self.pair_fits.values().flatten().copied().collect();
        out.sort_by(|x, y| {
            (x.vocal, x.music, x.vocal_leaves).cmp(&(y.vocal, y.music, y.vocal_leaves))
        });
        out
    }

    /// Every entry of the mashup map the planner was given, in a fixed order.
    pub fn mashups(&self) -> Vec<MashupFit> {
        self.mashups.values().copied().collect()
    }

    /// The songs whose parts fit with `id`'s well enough to be partners (TX-07: an entry of the
    /// map kept for them, scoring `planner.mashup.partner_score` or more, either song giving
    /// the vocal), each with its best score, best first. What selection (TX-10) weighs.
    pub fn mashup_partners(&self, id: TrackId) -> Vec<(TrackId, f32)> {
        let Some(&i) = self.index.get(&id) else {
            return Vec::new();
        };
        let mut best: HashMap<usize, f32> = HashMap::new();
        for (&(a, b), fits) in &self.pair_fits {
            let other = if a == i {
                b
            } else if b == i {
                a
            } else {
                continue;
            };
            for f in fits {
                if f64::from(f.score) >= self.cfg.mashup.partner_score {
                    let e = best.entry(other).or_insert(f.score);
                    *e = e.max(f.score);
                }
            }
        }
        let mut out: Vec<(TrackId, f32)> = best
            .into_iter()
            .map(|(j, s)| (self.tracks[j].id(), s))
            .collect();
        out.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
        out
    }

    /// Whether `b` is a mashup partner of `a` (either way round).
    fn is_partner(&self, a: usize, b: usize) -> bool {
        let good = |fits: Option<&Vec<MashupFit>>| {
            fits.is_some_and(|v| {
                v.iter()
                    .any(|f| f64::from(f.score) >= self.cfg.mashup.partner_score)
            })
        };
        good(self.pair_fits.get(&(a, b))) || good(self.pair_fits.get(&(b, a)))
    }

    /// Whether the engine has a deck for a tease (TX-08).
    pub(crate) fn teases(&self) -> bool {
        self.teases
    }

    /// The kept entries for the song `a` leaving into `b`.
    pub(crate) fn pair_mashups_of(&self, a: TrackId, b: TrackId) -> &[MashupFit] {
        match (self.index.get(&a), self.index.get(&b)) {
            (Some(&a), Some(&b)) => self.pair_mashups(a, b),
            _ => &[],
        }
    }

    /// The kept entries for `a` leaving into `b`.
    fn pair_mashups(&self, a: usize, b: usize) -> &[MashupFit] {
        self.pair_fits.get(&(a, b)).map_or(&[], Vec::as_slice)
    }

    /// Keeps the best entries per song and role, keyed by the pair they serve.
    fn keep_mashups(&mut self) {
        let mut by_song: HashMap<(TrackId, bool), Vec<MashupFit>> = HashMap::new();
        for f in self.mashups.values() {
            if self.index.contains_key(&f.vocal) && self.index.contains_key(&f.music) {
                by_song
                    .entry((f.vocal, f.vocal_leaves))
                    .or_default()
                    .push(*f);
            }
        }
        let keep = self.cfg.mashup.partners as usize;
        let mut pair_fits: HashMap<(usize, usize), Vec<MashupFit>> = HashMap::new();
        for (_, mut fits) in by_song {
            fits.sort_by(|x, y| y.score.total_cmp(&x.score).then(x.music.cmp(&y.music)));
            for f in fits.into_iter().take(keep) {
                let (v, m) = (self.index[&f.vocal], self.index[&f.music]);
                let key = if f.vocal_leaves { (v, m) } else { (m, v) };
                pair_fits.entry(key).or_default().push(f);
            }
        }
        for v in pair_fits.values_mut() {
            v.sort_by(|x, y| {
                (x.vocal, x.vocal_leaves, x.vocal_bar).cmp(&(y.vocal, y.vocal_leaves, y.vocal_bar))
            });
        }
        self.pair_fits = pair_fits;
        // Pair choices were made without them.
        self.cache.borrow_mut().clear();
    }

    /// Planner configuration, as played at the style (`PlannerConfig::styled`).
    pub fn config(&self) -> &PlannerConfig {
        &self.cfg
    }

    /// The style the planner plays at, 0 (regular) to 1 (funky) (TX-10).
    pub fn style(&self) -> f64 {
        self.cfg.variety.style
    }

    /// Plays at `style` (clamped to 0..=1) from the next plan on (TX-10, `POST /v1/style`).
    /// Returns false when nothing changed.
    pub fn set_style(&mut self, style: f64) -> bool {
        let style = if style.is_finite() {
            style.clamp(0.0, 1.0)
        } else {
            return false;
        };
        if (style - self.base.variety.style).abs() < 1e-12 {
            return false;
        }
        self.base.variety.style = style;
        self.cfg = self.base.styled();
        // Pair choices were made at the old style.
        self.cache.borrow_mut().clear();
        self.keep_mashups();
        true
    }

    /// Number of tracks.
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Whether there are no tracks.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Whether the planner has this track.
    pub fn contains(&self, id: TrackId) -> bool {
        self.index.contains_key(&id)
    }

    /// Never chooses `id` again (its file can no longer be read). Returns false for a track
    /// the planner does not have.
    pub fn exclude(&mut self, id: TrackId) -> bool {
        match self.index.get(&id) {
            Some(&i) => {
                self.excluded.insert(i);
                true
            }
            None => false,
        }
    }

    /// Whether `id`'s separated stems are ready for playback (ST-04): from the next plan on,
    /// transitions between two tracks with stems hand vocals over through stem lanes. Returns
    /// false for a track the planner does not have, or when nothing changed.
    pub fn set_stems(&mut self, id: TrackId, ready: bool) -> bool {
        let Some(&i) = self.index.get(&id) else {
            return false;
        };
        if self.tracks[i].track.has_stems == ready {
            return false;
        }
        self.tracks[i].track.has_stems = ready;
        // Pair choices involving it were made under the old answer.
        self.cache.borrow_mut().clear();
        self.prepared.borrow_mut().tracks.remove(&i);
        true
    }

    /// Whether `id`'s stems are ready for playback.
    pub fn has_stems(&self, id: TrackId) -> bool {
        self.index
            .get(&id)
            .is_some_and(|&i| self.tracks[i].track.has_stems)
    }

    /// Tracks the planner must not choose on its own (vetoed by the host); a request or a
    /// forced step may still name them. Replaces the previous set.
    pub fn set_avoided(&mut self, ids: &[TrackId]) {
        self.avoided = ids
            .iter()
            .filter_map(|id| self.index.get(id).copied())
            .collect();
    }

    /// Whether `id` was excluded.
    pub fn is_excluded(&self, id: TrackId) -> bool {
        self.index
            .get(&id)
            .is_some_and(|i| self.excluded.contains(i))
    }

    /// What a track may be used for in transitions, as the planner judges it from its
    /// analysis and the confidence thresholds. `None` for a track the planner does not have.
    pub fn capability(&self, id: TrackId) -> Option<MixCapability> {
        Some(self.tracks[*self.index.get(&id)?].capability)
    }

    /// Seconds per beat of a track at its global tempo, if it has a grid.
    pub fn beat_period(&self, id: TrackId) -> Option<f64> {
        self.tracks[*self.index.get(&id)?]
            .bpm()
            .filter(|b| *b > 0.0)
            .map(|b| 60.0 / b)
    }

    /// An empty set opening with `first` (or the track closest to the arc's start).
    pub fn begin(&self, first: Option<TrackId>) -> Result<SetPlan, PlanError> {
        if self.tracks.is_empty() {
            return Err(PlanError::NoTracks);
        }
        let first = match first {
            Some(id) => self.idx(id)?,
            None => self.opening(),
        };
        Ok(SetPlan {
            first: self.tracks[first].id(),
            first_start_s: self.tracks[first].audible().0,
            fade_in_s: 0.0,
            steps: Vec::new(),
        })
    }

    /// An empty set resuming `track` at `position_s` of its audio, fading in over `fade_in_s`.
    pub fn begin_at(
        &self,
        track: TrackId,
        position_s: f64,
        fade_in_s: f64,
    ) -> Result<SetPlan, PlanError> {
        let t = &self.tracks[self.idx(track)?];
        let (start, end) = t.audible();
        Ok(SetPlan {
            first: track,
            first_start_s: position_s.clamp(start, (end - 1.0).max(start)),
            fade_in_s: fade_in_s.max(0.0),
            steps: Vec::new(),
        })
    }

    /// The predicted loudness of a transition between two of the planner's tracks (TR-09):
    /// the mix and each song's part, and the hole and jump. `None` without the loudness or
    /// grid the prediction needs.
    pub fn predict(&self, spec: &TransitionSpec) -> Option<crate::predict::Prediction> {
        let (a, b) = (self.prepared(spec.outgoing)?, self.prepared(spec.incoming)?);
        crate::predict::predict(&a, &b, spec, &self.cfg)
    }

    /// A track's phrase starts (bars) as the planner uses them: every section start and every
    /// `phrase_bars` bars inside a section.
    pub fn phrase_starts(&self, id: TrackId) -> Option<Vec<i32>> {
        self.prepared(id).map(|p| p.phrase_starts.clone())
    }

    /// A track as it was given to the planner.
    pub fn track(&self, id: TrackId) -> Option<&PlanTrack> {
        self.index.get(&id).map(|&i| &self.tracks[i].track)
    }

    /// Where the track's phrases start that a skip may leave on (TX-12): the planner's phrase
    /// starts, outside a fade-out where the mix map knows one, in seconds of the track, in
    /// order. Empty for a track without a grid.
    pub fn skip_exits_s(&self, id: TrackId) -> Vec<f64> {
        let Some(p) = self.prepared(id) else {
            return Vec::new();
        };
        let fading = |bar: i32| {
            p.mix_map()
                .is_some_and(|m| m.points.iter().any(|x| x.bar == bar && x.in_fade_out))
        };
        p.phrase_starts
            .iter()
            .filter(|&&bar| !fading(bar))
            .filter_map(|&bar| p.bar_time(bar))
            .collect()
    }

    pub(crate) fn prepared(&self, id: TrackId) -> Option<Arc<Prepared>> {
        self.index.get(&id).map(|&i| self.prep(i))
    }

    /// Track `i` prepared with its analysis: from the cache, or made now (its analysis read
    /// if it is stored) and kept, dropping the least recently used beyond the cache's size.
    fn prep(&self, i: usize) -> Arc<Prepared> {
        let mut cache = self.prepared.borrow_mut();
        cache.clock += 1;
        let now = cache.clock;
        if let Some((p, used)) = cache.tracks.get_mut(&i) {
            *used = now;
            return Arc::clone(p);
        }
        let entry = &self.tracks[i];
        let p = Arc::new(Prepared::new(
            entry,
            entry.track.load(),
            &self.engine,
            self.cfg.transitions.phrase_bars,
        ));
        if cache.tracks.len() >= PREPARED_CACHE_TRACKS
            && let Some(oldest) = cache
                .tracks
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(k, _)| *k)
        {
            cache.tracks.remove(&oldest);
        }
        cache.tracks.insert(i, (Arc::clone(&p), now));
        p
    }

    fn idx(&self, id: TrackId) -> Result<usize, PlanError> {
        self.index
            .get(&id)
            .copied()
            .ok_or(PlanError::UnknownTrack(id))
    }

    /// Plans a set through every track, opening with `first` (or the track closest to the
    /// energy arc's start), honouring `requests` (each applied before the step with that index).
    pub fn plan_set(
        &self,
        first: Option<TrackId>,
        requests: &[(usize, Request)],
    ) -> Result<SetPlan, PlanError> {
        if self.tracks.is_empty() {
            return Err(PlanError::NoTracks);
        }
        let first = match first {
            Some(id) => self.idx(id)?,
            None => self.opening(),
        };
        let first_start_s = self.tracks[first].audible().0;
        let mut state = SetState {
            history: vec![self.tracks[first].id()],
            current_pitch: 0,
            current_free_from_s: first_start_s,
            set_length: self.tracks.len(),
            recent: Vec::new(),
            seed: seed_of(self.tracks[first].id()),
        };
        let mut queue: Vec<TrackId> = Vec::new();
        let mut steps = Vec::new();
        while state.history.len() < self.tracks.len() {
            let i = steps.len();
            for (_, request) in requests.iter().filter(|(at, _)| *at == i) {
                self.apply(&state, request, &mut queue)?;
            }
            let step = match queue.first().copied() {
                Some(next) => {
                    queue.remove(0);
                    self.transition(&state, next, false)?
                }
                None => match self.next(&state) {
                    Some(step) => step,
                    None => break,
                },
            };
            state.history.push(step.track);
            state.current_pitch = step.transition.pitch_shift_semitones;
            state.current_free_from_s = step.free_from_s;
            remember(&mut state.recent, &step.transition, &self.cfg.variety);
            steps.push(step);
        }
        Ok(SetPlan {
            first: self.tracks[first].id(),
            first_start_s,
            fade_in_s: 0.0,
            steps,
        })
    }

    /// Updates the forced queue for a request. Requests for tracks already played are ignored.
    pub fn apply(
        &self,
        state: &SetState,
        request: &Request,
        queue: &mut Vec<TrackId>,
    ) -> Result<(), PlanError> {
        let played = |t: &TrackId| state.history.contains(t);
        match request {
            Request::PlayNext(t) => {
                self.idx(*t)?;
                if played(t) {
                    return Ok(());
                }
                queue.retain(|q| q != t);
                queue.insert(0, *t);
            }
            Request::PlaySoon { track, within } => {
                self.idx(*track)?;
                if played(track) || queue.iter().take(*within as usize).any(|q| q == track) {
                    return Ok(());
                }
                // Keep any play_next at the front; the route starts after it.
                let keep = usize::from(queue.first().is_some_and(|_| *within > 1));
                queue.truncate(keep);
                let budget = within.saturating_sub(keep as u32).max(1);
                let mut from = state.clone();
                for &q in queue.iter() {
                    from.history.push(q);
                }
                let route = self.route(&from, *track, budget)?;
                queue.extend(route);
            }
        }
        Ok(())
    }

    /// The best next step by beam search, or `None` when every track has played.
    pub fn next(&self, state: &SetState) -> Option<Step> {
        self.next_traced(state).map(|(step, _)| step)
    }

    /// [`Planner::next`], with the songs it compared for the slot.
    pub fn next_traced(&self, state: &SetState) -> Option<(Step, Shortlist)> {
        let current = *self.index.get(state.history.last()?)?;
        let used: BTreeSet<usize> = state
            .history
            .iter()
            .filter_map(|id| self.index.get(id).copied())
            .collect();
        let root = Node {
            last: current,
            pitch: state.current_pitch,
            free_from: state.current_free_from_s,
            cost: 0.0,
            path: Vec::new(),
            recent: state.recent.clone(),
        };
        let mut beams = vec![root];
        let mut best_complete: Option<Node> = None;
        // Depth 0: every song compared for the next slot, with its step.
        let mut first: Vec<(usize, Step)> = Vec::new();
        let history = self.played(state);
        for depth in 0..self.cfg.sequencing.lookahead_tracks as usize {
            let mut next = Vec::new();
            for node in &beams {
                let position = state.history.len() + depth;
                let path_ids: Vec<usize> = node.path.iter().map(|(i, _, _)| *i).collect();
                // What links read: the songs played, then this path (TX-11).
                let played: Vec<usize> = history.iter().chain(&path_ids).copied().collect();
                for cand in self.candidates(state, &used, &path_ids, node) {
                    let (choice, cost) = self.pair_after(
                        &played,
                        node.pitch,
                        node.free_from,
                        cand,
                        position,
                        state.set_length,
                        &node.recent,
                        state.seed,
                    );
                    if depth == 0 {
                        first.push((
                            cand,
                            self.step(cand, &choice, cost, node.last, position, state.set_length),
                        ));
                    }
                    let mut child = node.clone();
                    child.last = cand;
                    child.pitch = choice.spec.pitch_shift_semitones;
                    child.free_from = choice.b_free_from_s;
                    child.cost += cost;
                    remember(&mut child.recent, &choice.spec, &self.cfg.variety);
                    child.path.push((cand, choice, cost));
                    next.push(child);
                }
            }
            if next.is_empty() {
                break;
            }
            next.sort_by(|x, y| {
                x.cost.total_cmp(&y.cost).then_with(|| {
                    let xi = x.path.iter().map(|p| p.0);
                    let yi = y.path.iter().map(|p| p.0);
                    xi.cmp(yi)
                })
            });
            next.truncate(self.cfg.sequencing.beam_width as usize);
            best_complete = next.first().cloned();
            beams = next;
        }
        let node = best_complete?;
        let (idx, choice, cost) = node.path.into_iter().next()?;
        let position = state.history.len();
        let step = self.step(idx, &choice, cost, current, position, state.set_length);
        // The shortlist: compared songs by step cost (ties by index), with the cheapest
        // surviving path through each.
        first.sort_by(|x, y| x.1.cost.total_cmp(&y.1.cost).then(x.0.cmp(&y.0)));
        let chosen_rank = first.iter().position(|(i, _)| *i == idx).unwrap_or(0);
        let path_cost = |i: usize| {
            beams
                .iter()
                .filter(|b| b.path.first().is_some_and(|p| p.0 == i))
                .map(|b| b.cost)
                .min_by(f64::total_cmp)
        };
        let keep = self.cfg.sequencing.shortlist as usize;
        let mut entries: Vec<ShortlistEntry> = first
            .iter()
            .take(keep)
            .map(|(i, s)| ShortlistEntry {
                step: s.clone(),
                path_cost: path_cost(*i),
                chosen: *i == idx,
            })
            .collect();
        if chosen_rank >= keep {
            entries.push(ShortlistEntry {
                step: step.clone(),
                path_cost: path_cost(idx),
                chosen: true,
            });
        }
        Some((
            step,
            Shortlist {
                entries,
                chosen_rank,
            },
        ))
    }

    /// The step from track `a` into track `b` by `choice` at total `cost`, with its parts.
    fn step(
        &self,
        b: usize,
        choice: &Choice,
        cost: f64,
        a: usize,
        position: usize,
        set_length: usize,
    ) -> Step {
        let (tempo, energy) = self.context_parts(a, b, choice, position, set_length);
        Step {
            track: self.tracks[b].id(),
            free_from_s: choice.b_free_from_s,
            transition: choice.spec.clone(),
            cost,
            parts: CostParts {
                tempo,
                energy,
                ..choice.parts
            },
            cut_short: None,
        }
    }

    /// For the next transition only (never inside the search): the cheapest feasible option of
    /// each technique from the current track into `to`, cheapest first, each with its parts.
    pub fn techniques(&self, state: &SetState, to: TrackId) -> Result<Vec<Step>, PlanError> {
        let current = self.idx(*state.history.last().ok_or(PlanError::NoTracks)?)?;
        let b = self.idx(to)?;
        let position = state.history.len();
        let (pa, pb) = (self.prep(current), self.prep(b));
        let choices = templates::per_technique(
            &PairInput {
                a: &pa,
                a_pitch: state.current_pitch,
                a_free_from_s: state.current_free_from_s,
                b: &pb,
                express: false,
                window: None,
                mashups: self.pair_mashups(current, b),
                teases: self.teases,
            },
            &self.cfg,
        );
        let played = self.played(state);
        Ok(choices
            .iter()
            .map(|c| {
                // Each with its variety part after what was just played (TX-03), and its link
                // (TX-11).
                let mut c = c.clone();
                let v = self.variety_cost(&state.recent, &c.spec);
                c.cost += v;
                c.parts.variety = v;
                self.link(&played, state.current_pitch, b, &state.recent, &mut c);
                let c = &c;
                let cost = c.cost + self.context_cost(current, b, c, position, state.set_length);
                self.step(b, c, cost, current, position, state.set_length)
            })
            .collect())
    }

    /// `choices` from the current track into `to` as steps, each with its variety part after
    /// what was just played and its tempo and energy parts (TX-04).
    pub(crate) fn as_steps(
        &self,
        state: &SetState,
        to: TrackId,
        choices: Vec<Choice>,
    ) -> Vec<Step> {
        let (Some(current), Some(&b)) = (
            state
                .history
                .last()
                .and_then(|id| self.index.get(id).copied()),
            self.index.get(&to),
        ) else {
            return Vec::new();
        };
        let position = state.history.len();
        let played = self.played(state);
        choices
            .into_iter()
            .map(|mut c| {
                let v = self.variety_cost(&state.recent, &c.spec);
                c.cost += v;
                c.parts.variety = v;
                self.link(&played, state.current_pitch, b, &state.recent, &mut c);
                let cost = c.cost + self.context_cost(current, b, &c, position, state.set_length);
                self.step(b, &c, cost, current, position, state.set_length)
            })
            .collect()
    }

    /// The best option of technique `template` from the current track into `to`, if the pair
    /// allows it (HU-06).
    pub fn transition_with(
        &self,
        state: &SetState,
        to: TrackId,
        template: dj_core::transition::TemplateKind,
    ) -> Result<Option<Step>, PlanError> {
        Ok(self
            .techniques(state, to)?
            .into_iter()
            .find(|s| s.transition.template == template))
    }

    /// The best transition from the current track straight into `to`.
    pub fn transition(
        &self,
        state: &SetState,
        to: TrackId,
        express: bool,
    ) -> Result<Step, PlanError> {
        let current = self.idx(*state.history.last().ok_or(PlanError::NoTracks)?)?;
        let b = self.idx(to)?;
        let (pa, pb) = (self.prep(current), self.prep(b));
        let input = PairInput {
            a: &pa,
            a_pitch: state.current_pitch,
            a_free_from_s: state.current_free_from_s,
            b: &pb,
            express,
            window: None,
            mashups: self.pair_mashups(current, b),
            teases: self.teases,
        };
        let position = state.history.len();
        let mut choice = if express {
            templates::best(&input, &self.cfg)
        } else {
            self.choose(
                templates::options(&input, &self.cfg),
                &state.recent,
                state.seed,
                position,
            )
        };
        self.link(
            &self.played(state),
            state.current_pitch,
            b,
            &state.recent,
            &mut choice,
        );
        let cost = choice.cost + self.context_cost(current, b, &choice, position, state.set_length);
        let (tempo, energy) = self.context_parts(current, b, &choice, position, state.set_length);
        Ok(Step {
            track: to,
            free_from_s: choice.b_free_from_s,
            transition: choice.spec.clone(),
            cost,
            parts: CostParts {
                tempo,
                energy,
                ..choice.parts
            },
            cut_short: None,
        })
    }

    /// Leaving the current track at the next good moment within `window` (seconds of the
    /// current track), what `skip` asks for (TR-14): the cheapest transition into any of
    /// `targets`, or, when `targets` is empty, into the songs the sequencer would consider
    /// next, with exit, target and technique chosen together. `sooner` uses the express set
    /// (short techniques, never a cut).
    pub fn skip(
        &self,
        state: &SetState,
        window: (f64, f64),
        targets: &[TrackId],
        sooner: bool,
    ) -> Result<Step, PlanError> {
        let current = self.idx(*state.history.last().ok_or(PlanError::NoTracks)?)?;
        let pool: Vec<usize> = if targets.is_empty() {
            let used: BTreeSet<usize> = state
                .history
                .iter()
                .filter_map(|id| self.index.get(id).copied())
                .collect();
            let root = Node {
                last: current,
                pitch: state.current_pitch,
                free_from: state.current_free_from_s,
                cost: 0.0,
                path: Vec::new(),
                recent: Vec::new(),
            };
            self.candidates(state, &used, &[], &root)
        } else {
            targets
                .iter()
                .map(|t| self.idx(*t))
                .collect::<Result<_, _>>()?
        };
        let mut best: Option<Step> = None;
        let position = state.history.len();
        let pa = self.prep(current);
        let played = self.played(state);
        for b in pool {
            let pb = self.prep(b);
            let input = PairInput {
                a: &pa,
                a_pitch: state.current_pitch,
                a_free_from_s: state.current_free_from_s,
                b: &pb,
                express: sooner,
                window: Some(window),
                mashups: self.pair_mashups(current, b),
                teases: self.teases,
            };
            // Any family whose preconditions hold inside the window, chosen as the sequencer
            // chooses (TX-12): with the variety terms after what was just played, so a skip
            // keeps V2 and the moment budget. "Sooner" takes the cheapest short technique.
            let options = within(templates::options(&input, &self.cfg), window);
            let mut choice = if sooner || options.is_empty() {
                templates::best(&input, &self.cfg)
            } else {
                self.choose(options, &state.recent, state.seed, position)
            };
            self.link(&played, state.current_pitch, b, &state.recent, &mut choice);
            let cost =
                choice.cost + self.context_cost(current, b, &choice, position, state.set_length);
            if best.as_ref().is_none_or(|s| cost < s.cost) {
                let (tempo, energy) =
                    self.context_parts(current, b, &choice, position, state.set_length);
                best = Some(Step {
                    track: self.tracks[b].id(),
                    free_from_s: choice.b_free_from_s,
                    transition: choice.spec.clone(),
                    cost,
                    parts: CostParts {
                        tempo,
                        energy,
                        ..choice.parts
                    },
                    cut_short: None,
                });
            }
        }
        best.ok_or(PlanError::NoTracks)
    }

    /// The tracks to play to reach `target` within `within` tracks: `[target]` alone, or bridge
    /// tracks followed by it when the bridged route's worst transition beats the direct one by
    /// the configured margin.
    pub fn route(
        &self,
        state: &SetState,
        target: TrackId,
        within: u32,
    ) -> Result<Vec<TrackId>, PlanError> {
        let current = self.idx(*state.history.last().ok_or(PlanError::NoTracks)?)?;
        let t = self.idx(target)?;
        let position = state.history.len();
        let n = state.set_length;
        let (_, direct_cost) = self.pair(
            current,
            state.current_pitch,
            state.current_free_from_s,
            t,
            position,
            n,
        );
        // A route is judged by its worst transition, then its total, then track order.
        let mut best: Option<(f64, f64, Vec<usize>)> = None;
        let used: BTreeSet<usize> = state
            .history
            .iter()
            .filter_map(|id| self.index.get(id).copied())
            .chain(std::iter::once(t))
            .collect();
        let max_bridges = within.saturating_sub(1) as usize;
        // Depth-first over bridge sequences drawn from the candidate pool.
        let mut stack: Vec<(usize, i8, f64, Vec<usize>, f64, f64)> = vec![(
            current,
            state.current_pitch,
            state.current_free_from_s,
            Vec::new(),
            0.0,
            0.0,
        )];
        while let Some((last, pitch, free, path, worst, sum)) = stack.pop() {
            if !path.is_empty() {
                let (_, to_target) = self.pair(last, pitch, free, t, position + path.len(), n);
                let candidate = (worst.max(to_target), sum + to_target, path.clone());
                if best
                    .as_ref()
                    .is_none_or(|b| route_order(&candidate, b).is_lt())
                {
                    best = Some(candidate);
                }
            }
            if path.len() >= max_bridges {
                continue;
            }
            let node = Node {
                last,
                pitch,
                free_from: free,
                cost: 0.0,
                path: Vec::new(),
                recent: Vec::new(),
            };
            let mut hist_state = state.clone();
            for &p in &path {
                hist_state.history.push(self.tracks[p].id());
            }
            for cand in self.candidates(&hist_state, &used, &path, &node) {
                let (choice, cost) = self.pair(last, pitch, free, cand, position + path.len(), n);
                let mut next_path = path.clone();
                next_path.push(cand);
                stack.push((
                    cand,
                    choice.spec.pitch_shift_semitones,
                    choice.b_free_from_s,
                    next_path,
                    worst.max(cost),
                    sum + cost,
                ));
            }
        }
        let margin = self.cfg.requests.play_soon_bridge_margin;
        let mut route = match best {
            Some((worst, _, path)) if worst < direct_cost * (1.0 - margin) => {
                path.into_iter().map(|i| self.tracks[i].id()).collect()
            }
            _ => Vec::new(),
        };
        route.push(target);
        Ok(route)
    }

    /// Candidate next tracks after `node`: unplayed, respecting artist separation (relaxed if
    /// nothing else is left), the best `candidate_pool` by a cheap pre-score; and, when a
    /// deliberate double is allowed (TX-11), the best `links.double_candidates` of the playing
    /// artist's songs besides.
    fn candidates(
        &self,
        state: &SetState,
        used: &BTreeSet<usize>,
        path: &[usize],
        node: &Node,
    ) -> Vec<usize> {
        let min_s = self.min_track_s;
        let free: Vec<usize> = (0..self.tracks.len())
            .filter(|i| {
                !used.contains(i)
                    && !path.contains(i)
                    && !self.excluded.contains(i)
                    && !self.avoided.contains(i)
            })
            .filter(|&i| {
                let (start, end) = self.tracks[i].audible();
                end - start >= min_s
            })
            .collect();
        let sep = self.cfg.sequencing.artist_separation_tracks as usize;
        let recent: Vec<&str> = state
            .history
            .iter()
            .filter_map(|id| self.index.get(id).map(|&i| &self.tracks[i]))
            .chain(path.iter().map(|&i| &self.tracks[i]))
            .rev()
            .take(sep)
            .filter_map(|p| p.track.artist())
            .collect();
        let separated: Vec<usize> = free
            .iter()
            .copied()
            .filter(|&i| {
                self.tracks[i]
                    .track
                    .artist()
                    .is_none_or(|a| !recent.contains(&a))
            })
            .collect();
        let doubles = self.double_candidates(state, path, node, &free, &separated);
        let pool = if separated.is_empty() {
            free
        } else {
            separated
        };
        let position = state.history.len() + path.len();
        let mut scored: Vec<(f64, usize)> = pool
            .into_iter()
            .map(|i| {
                (
                    self.prescore(node.last, node.pitch, i, position, state.set_length),
                    i,
                )
            })
            .collect();
        scored.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        scored.truncate(self.cfg.sequencing.candidate_pool as usize);
        let mut out: Vec<usize> = scored.into_iter().map(|(_, i)| i).collect();
        let mut extra: Vec<(f64, usize)> = doubles
            .into_iter()
            .filter(|i| !out.contains(i))
            .map(|i| {
                (
                    self.prescore(node.last, node.pitch, i, position, state.set_length),
                    i,
                )
            })
            .collect();
        extra.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        extra.truncate(self.cfg.links.double_candidates as usize);
        out.extend(extra.into_iter().map(|(_, i)| i));
        out
    }

    /// The playing artist's songs among `free` that separation left out, when a deliberate
    /// double is allowed after the songs played and `path` (TX-11); empty otherwise.
    fn double_candidates(
        &self,
        state: &SetState,
        path: &[usize],
        node: &Node,
        free: &[usize],
        separated: &[usize],
    ) -> Vec<usize> {
        let l = &self.cfg.links;
        if !l.enabled || l.double_bonus <= 0.0 || l.double_candidates == 0 {
            return Vec::new();
        }
        let played: Vec<usize> = self
            .played(state)
            .into_iter()
            .chain(path.iter().copied())
            .collect();
        if played.last() != Some(&node.last)
            || !self.links.double_allowed(
                &played,
                l,
                self.cfg.sequencing.artist_separation_tracks as usize,
            )
        {
            return Vec::new();
        }
        let artist = self.links.artist(node.last);
        free.iter()
            .copied()
            .filter(|i| !separated.contains(i) && self.links.artist(*i) == artist)
            .collect()
    }

    /// Cheap pre-score: tempo, key (full overlap) and energy, without transition planning.
    fn prescore(&self, a: usize, a_pitch: i8, b: usize, position: usize, set_length: usize) -> f64 {
        let (ta, tb) = (&self.tracks[a], &self.tracks[b]);
        let sel = &self.cfg.selection;
        let tempo = match (ta.bpm(), tb.bpm()) {
            (Some(x), Some(y)) => self.tempo_cost(match_tempo(x, y, &self.cfg.tempo).gap),
            _ => 0.5,
        };
        let key = key_cost(shifted(ta.key(), a_pitch), tb.key(), &self.cfg.key);
        // A mashup partner of the song playing is told to selection (TX-07; TX-10 weighs it).
        let partner = if self.cfg.mashup.enabled && self.is_partner(a, b) {
            self.cfg.mashup.partner_bonus
        } else {
            0.0
        };
        sel.tempo_weight * tempo
            + sel.key_weight * key
            + sel.energy_weight * self.energy_cost(a, b, position, set_length)
            - partner
    }

    fn tempo_cost(&self, gap: f64) -> f64 {
        (gap / (3.0 * self.cfg.tempo.sync_with_ramp_max.max(1e-6))).min(1.0)
    }

    /// Distance from the energy arc, plus any drop the arc does not ask for, plus the step
    /// between the songs' body levels after normalization beyond its tolerance (V6, TX-01),
    /// in energy-arc units (the level-step weight over the energy weight).
    fn energy_cost(&self, a: usize, b: usize, position: usize, set_length: usize) -> f64 {
        self.arc_cost(a, b, position, set_length) + self.level_step_cost(a, b)
    }

    /// The level step between `a` and `b` beyond its tolerance, weighed as an energy cost.
    fn level_step_cost(&self, a: usize, b: usize) -> f64 {
        let sel = &self.cfg.selection;
        let (Some(la), Some(lb)) = (self.tracks[a].body_db(), self.tracks[b].body_db()) else {
            return 0.0;
        };
        let excess = ((la - lb).abs() - sel.level_step_tolerance_lu).max(0.0);
        sel.level_step_weight * excess / sel.energy_weight.max(1e-6)
    }

    /// Distance from the energy arc, plus any drop the arc does not ask for.
    fn arc_cost(&self, a: usize, b: usize, position: usize, set_length: usize) -> f64 {
        let e = &self.cfg.energy;
        // The arc with its waves (TX-10).
        let (ta, tb) = (
            e.target_at(position.saturating_sub(1), set_length),
            e.target_at(position, set_length),
        );
        let (ea, eb) = (self.tracks[a].energy(), self.tracks[b].energy());
        let mut cost = (eb - tb).abs();
        let arc_drop = ta - tb;
        let drop = ea - eb;
        if drop > e.max_drop_without_arc && drop > arc_drop + e.max_drop_without_arc {
            cost += drop - e.max_drop_without_arc;
        }
        cost
    }

    fn context_cost(
        &self,
        a: usize,
        b: usize,
        choice: &Choice,
        position: usize,
        set_length: usize,
    ) -> f64 {
        let sel = &self.cfg.selection;
        let tempo = choice.tempo_gap.map_or(0.5, |g| self.tempo_cost(g));
        sel.tempo_weight * tempo + sel.energy_weight * self.energy_cost(a, b, position, set_length)
    }

    /// The tempo and energy parts of [`Planner::context_cost`].
    fn context_parts(
        &self,
        a: usize,
        b: usize,
        choice: &Choice,
        position: usize,
        set_length: usize,
    ) -> (f64, f64) {
        let sel = &self.cfg.selection;
        let tempo = choice.tempo_gap.map_or(0.5, |g| self.tempo_cost(g));
        (
            sel.tempo_weight * tempo,
            sel.energy_weight * self.energy_cost(a, b, position, set_length),
        )
    }

    /// Transition and total cost of `a → b` at set `position`, with nothing played before
    /// (requests' routes).
    fn pair(
        &self,
        a: usize,
        a_pitch: i8,
        a_free_from: f64,
        b: usize,
        position: usize,
        set_length: usize,
    ) -> (Choice, f64) {
        self.pair_after(&[a], a_pitch, a_free_from, b, position, set_length, &[], 0)
    }

    /// Transition and total cost of `a → b` at set `position`, `a` the last of `played` (the
    /// songs played, in order, never empty: what links read, TX-11), after the transitions `recent`
    /// (variety, TX-03), near-equal options chosen by `seed`.
    #[allow(clippy::too_many_arguments)]
    fn pair_after(
        &self,
        played: &[usize],
        a_pitch: i8,
        a_free_from: f64,
        b: usize,
        position: usize,
        set_length: usize,
        recent: &[RecentTechnique],
        seed: u64,
    ) -> (Choice, f64) {
        let a = played.last().copied().unwrap_or(b);
        let key = (a, b, a_pitch, a_free_from.to_bits());
        let cached = self.cache.borrow().get(&key).cloned();
        let options = match cached {
            Some(c) => c,
            None => {
                let (pa, pb) = (self.prep(a), self.prep(b));
                let c = templates::options(
                    &PairInput {
                        a: &pa,
                        a_pitch,
                        a_free_from_s: a_free_from,
                        b: &pb,
                        express: false,
                        window: None,
                        mashups: self.pair_mashups(a, b),
                        teases: self.teases,
                    },
                    &self.cfg,
                );
                self.cache.borrow_mut().insert(key, c.clone());
                c
            }
        };
        // A pair of mashup partners whose passage is playable here and predicted clean is worth
        // `mashup.partner_bonus` in the song choice itself (TX-10), whichever option plays.
        let partner = self.cfg.mashup.enabled
            && options.iter().any(|c| {
                c.spec.template == TemplateKind::MashupPassage
                    && !c.risky
                    && c.parts.predicted_gates <= 0.0
                    && self.wow(&c.spec) > 0.0
            });
        let mut choice = self.choose(options, recent, seed, position);
        if partner {
            // Counted with variety, so a step's parts still add up to its cost.
            choice.cost -= self.cfg.mashup.partner_bonus;
            choice.parts.variety -= self.cfg.mashup.partner_bonus;
        }
        self.link(played, a_pitch, b, recent, &mut choice);
        let cost = choice.cost + self.context_cost(a, b, &choice, position, set_length);
        (choice, cost)
    }

    /// The tracks of `state.history` the planner has, in order (the song playing last).
    fn played(&self, state: &SetState) -> Vec<usize> {
        state
            .history
            .iter()
            .filter_map(|id| self.index.get(id).copied())
            .collect()
    }

    /// Gives `choice` (into `b`, after `played`, the song playing last at `a_pitch`, and the
    /// transitions `recent`) the link it makes, if any (TX-11): its bonus comes off the cost,
    /// in the `link` part, only when the transition is predicted clean (no gate predicted to
    /// fail, not risky) and its family is not over its share of the spread window (V1: a link
    /// never pays for the technique the set already plays most); a link that cannot be used is
    /// not recorded.
    fn link(
        &self,
        played: &[usize],
        a_pitch: i8,
        b: usize,
        recent: &[RecentTechnique],
        choice: &mut Choice,
    ) {
        if choice.spec.link.is_some()
            || choice.risky
            || choice.parts.predicted_gates > 0.0
            || !self.cfg.links.enabled
            || over_spread(&self.cfg.variety, recent, choice.spec.template)
        {
            return;
        }
        let Some(&a) = played.last() else {
            return;
        };
        let keys = (
            shifted(self.tracks[a].key(), a_pitch),
            shifted(self.tracks[b].key(), choice.spec.pitch_shift_semitones),
        );
        if let Some((link, bonus)) = self.links.link(
            played,
            b,
            keys,
            &self.cfg.links,
            self.cfg.sequencing.artist_separation_tracks as usize,
        ) {
            choice.spec.link = Some(link);
            choice.cost -= bonus;
            choice.parts.link = -bonus;
        }
    }

    /// The option to play after `recent` (TX-03): each option's cost with its variety part
    /// (the plain crossfade only when it is the cheapest without it), then, among those within `choice_margin` of the cheapest, the one the seed and the
    /// position pick.
    fn choose(
        &self,
        options: Vec<Choice>,
        recent: &[RecentTechnique],
        seed: u64,
        position: usize,
    ) -> Choice {
        // A reset too soon after another is refused while anything else is offered (TX-09).
        let v = &self.cfg.variety;
        let options: Vec<Choice> = if options.iter().any(|c| !reset_too_soon(v, recent, &c.spec)) {
            options
                .into_iter()
                .filter(|c| !reset_too_soon(v, recent, &c.spec))
                .collect()
        } else {
            options
        };
        // A moment over the budget is refused while a clean option of another kind is offered
        // (TX-10, plan 1.3: the style's V4 band holds; before, it only cost
        // `moment_over_budget_cost`, which the spread term could outweigh).
        let clean = |c: &Choice| {
            !over_budget(v, recent, &c.spec)
                && c.spec.template != TemplateKind::PlainCrossfade
                && c.parts.predicted_gates <= 0.0
                && !third_in_a_row(recent, c.spec.template)
        };
        let options: Vec<Choice> = if options.iter().any(clean) {
            options
                .into_iter()
                .filter(|c| !over_budget(v, recent, &c.spec))
                .collect()
        } else {
            options
        };
        // Variety only chooses among the cheapest option before variety and options the
        // prediction puts safely inside every gate; the plain crossfade is the last resort,
        // never chosen over another family that is cheaper without variety.
        let plain = |c: &Choice| c.spec.template == TemplateKind::PlainCrossfade;
        let cheapest = options
            .iter()
            .enumerate()
            .min_by(|(_, x), (_, y)| x.cost.total_cmp(&y.cost))
            .map(|(i, _)| i);
        let cheapest_plain = cheapest.is_none_or(|i| plain(&options[i]));
        let mut scored: Vec<Choice> = options
            .into_iter()
            .enumerate()
            .filter(|(i, c)| Some(*i) == cheapest || ((cheapest_plain || !plain(c)) && !c.risky))
            .map(|(_, c)| c)
            .map(|mut c| {
                let v = self.variety_cost(recent, &c.spec);
                c.cost += v;
                c.parts.variety = v;
                c
            })
            .collect();
        scored.sort_by(|x, y| {
            x.cost
                .total_cmp(&y.cost)
                .then_with(|| x.spec.variant().cmp(&y.spec.variant()))
        });
        let best = scored.first().map_or(0.0, |c| c.cost);
        let near = scored
            .iter()
            .take_while(|c| c.cost <= best + self.cfg.variety.choice_margin)
            .count()
            .max(1);
        let pick = (mix(seed ^ (position as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)) % near as u64)
            as usize;
        scored.swap_remove(pick.min(scored.len().saturating_sub(1)))
    }

    /// Whether `spec` after `recent` breaks a variety rule outright (TX-03): the same variant
    /// as the last transition, a family a third time in a row (V2), a moment over the
    /// budget (V4), or a reset too soon after another (TX-09).
    pub(crate) fn breaks_variety(&self, recent: &[RecentTechnique], spec: &TransitionSpec) -> bool {
        let v = &self.cfg.variety;
        let variant = recent.last().is_some_and(|r| r.variant == spec.variant());
        let last_two: Vec<&RecentTechnique> = recent.iter().rev().take(2).collect();
        let run = last_two.len() == 2 && last_two.iter().all(|r| r.family == spec.template);
        let moment = over_budget(v, recent, spec);
        variant || run || moment || reset_too_soon(v, recent, spec)
    }

    /// The variety part of a transition's cost after `recent` (TX-03): its family again, more
    /// the more recent (a big moment within the moment window, in full); a third of a family
    /// in a row; the same variant as the last; a moment over the budget; the family over its
    /// share of the spread window, less a range bonus for one new to it and a stems bonus for
    /// a stem technique (TX-10); less its family's wow at the style.
    fn variety_cost(&self, recent: &[RecentTechnique], spec: &TransitionSpec) -> f64 {
        let v = &self.cfg.variety;
        let family = spec.template;
        let window = v.window as usize;
        let mut cost = 0.0;
        let mut weight = v.family_penalty;
        for r in recent.iter().rev().take(window) {
            if r.family == family {
                cost += weight;
            }
            weight *= v.recency_decay;
        }
        // The same big moment again within the moment window (TX-09): a trick the room heard.
        if TemplateKind::MOMENTS.contains(&family)
            && recent
                .iter()
                .rev()
                .take(v.moment_window as usize)
                .skip(window)
                .any(|r| r.family == family)
        {
            cost += v.family_penalty;
        }
        if third_in_a_row(recent, family) {
            cost += v.run_penalty;
        }
        if recent.last().is_some_and(|r| r.variant == spec.variant()) {
            cost += v.variant_margin;
        }
        if over_budget(v, recent, spec) {
            cost += v.moment_over_budget_cost;
        }
        if reset_too_soon(v, recent, spec) {
            cost += v.moment_over_budget_cost;
        }
        // The set's spread and range (TX-10, V1 and V3): a family over its share of the last
        // `spread_window` transitions, this one counted, pays for each share more; one absent
        // from a full window is worth `range_bonus`.
        let span = (v.spread_window as usize).max(1);
        let earlier: Vec<&RecentTechnique> = recent.iter().rev().take(span - 1).collect();
        let used = earlier.iter().filter(|r| r.family == family).count();
        let share = (used + 1) as f64 / span as f64;
        cost += v.spread_penalty * (share - v.spread_share).max(0.0);
        if used == 0 && earlier.len() + 1 >= span {
            cost -= v.range_bonus;
        }
        // A stem technique with both songs' stems playing (V7).
        if self.plays_stems(spec) {
            cost -= v.stems_bonus;
        }
        cost - v.wow_weight * 2.0 * v.style * self.wow(spec)
    }

    /// Whether `spec` is a stem technique played with both songs' stems (the set scorecard's
    /// V7, as the audit counts it).
    fn plays_stems(&self, spec: &TransitionSpec) -> bool {
        let stems = |id: TrackId| self.has_stems(id);
        let family = matches!(
            spec.template,
            TemplateKind::VocalSafeBlend
                | TemplateKind::PartSwap
                | TemplateKind::DrumsBridge
                | TemplateKind::AcapellaBridge
                | TemplateKind::HalfDoubleTime
                | TemplateKind::MashupPassage
                | TemplateKind::LoopIn
        ) || (spec.template == TemplateKind::EchoOut
            && spec.variant().contains("/vocal"))
            || (spec.template == TemplateKind::TeaseRecall && spec.variant().contains("/no-vocal"));
        family && stems(spec.outgoing) && stems(spec.incoming)
    }

    /// What `spec`'s family adds to a set (ADR 0033): its wow value, except that a mashup
    /// passage earns it only on a pair of partners (TX-07, `planner.mashup.partner_score`).
    fn wow(&self, spec: &TransitionSpec) -> f64 {
        let wow = self.cfg.templates.get(spec.template).wow;
        match spec.params.mashup {
            Some(m) if f64::from(m.score) < self.cfg.mashup.partner_score => 0.0,
            _ => wow,
        }
    }

    /// The opening track: closest to the arc's starting energy (with its wave), preferring
    /// fully mixable tracks; ties by id.
    fn opening(&self) -> usize {
        let target = self.cfg.energy.target_at(0, self.tracks.len());
        let mut best = (f64::INFINITY, 0usize);
        for (i, t) in self.tracks.iter().enumerate() {
            let penalty = match t.capability {
                dj_core::analysis::MixCapability::Full => 0.0,
                _ => 1.0,
            };
            let score = (t.energy() - target).abs() + penalty;
            if score < best.0 - 1e-12 {
                best = (score, i);
            }
        }
        best.1
    }
}

/// The options whose pivot lies inside a skip's `window` (seconds of the outgoing song), in
/// their order (TX-12): a family that does not read the window itself cannot take a skip
/// past the wait it promised.
pub(crate) fn within(options: Vec<Choice>, window: (f64, f64)) -> Vec<Choice> {
    const EPS_S: f64 = 1e-3;
    let (lo, hi) = window;
    options
        .into_iter()
        .filter(|c| c.spec.outgoing_s >= lo - EPS_S && c.spec.outgoing_s <= hi + EPS_S)
        .collect()
}

/// A 64-bit mix (splitmix64's finalizer): spreads a seed and an index over the choices.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn route_order(x: &(f64, f64, Vec<usize>), y: &(f64, f64, Vec<usize>)) -> std::cmp::Ordering {
    x.0.total_cmp(&y.0)
        .then(x.1.total_cmp(&y.1))
        .then_with(|| x.2.cmp(&y.2))
}

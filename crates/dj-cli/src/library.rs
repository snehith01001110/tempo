//! The playable library of a folder, and a cache of decoded tracks.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use dj_analysis::decode::file_decoder;
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_engine::{MediaLibrary, StemBuffers, StemWindow, TrackBuffer};
use dj_library::Library;
use dj_planner::PlanTrack;

use crate::analyze::{AnalyzeArgs, Common};

/// Every playable track under a folder.
pub(crate) struct Tracks {
    /// For the planner.
    pub(crate) plan: Vec<PlanTrack>,
    /// Where each track's file is.
    pub(crate) paths: HashMap<TrackId, PathBuf>,
    /// Tags and length, for display.
    pub(crate) meta: HashMap<TrackId, TrackMeta>,
    /// Each track's vocal lines (start, end in seconds), where its stems or Apple's analysis
    /// tell (AN-03, ST-06).
    pub(crate) vocal_lines: HashMap<TrackId, Vec<(f64, f64)>>,
    /// Where each track's vocal lines came from (for the show, SH-10).
    pub(crate) vocal_sources: HashMap<TrackId, dj_server::VocalSource>,
    /// The mashup map's entries among the tracks with stems (TX-07), for the planner.
    pub(crate) mashups: Vec<dj_core::mashup::MashupFit>,
    /// What building them did.
    pub(crate) mashup_work: crate::mashup::MapWork,
    /// Where the analyses of tracks that keep them in the library are read from (PF-06);
    /// `None` when every analysis is held.
    pub(crate) stored: Option<Arc<crate::stored::StoredAnalyses>>,
}

/// What a track is shown with, besides its file name.
#[derive(Clone, Debug, Default)]
pub(crate) struct TrackMeta {
    /// Title tag.
    pub(crate) title: Option<String>,
    /// Artist tag.
    pub(crate) artist: Option<String>,
    /// Length of the audio, in seconds.
    pub(crate) duration_s: f64,
}

impl Tracks {
    /// Marks the tracks whose stems are stored and measured for the configured separator
    /// (ST-04), and takes each track's activity from whichever source it has (AN-03), fixed
    /// for the set: stems that arrive later change `has_stems` only, so a replay sees the same
    /// analyses. The mashup map's entries among them are read from the library, and those not
    /// stored computed when `compute` (offline commands; the live process computes them in the
    /// background, TX-07). Returns the tracks with stems.
    pub(crate) fn mark_stems(
        &mut self,
        config: &Config,
        models: &Path,
        db: &Path,
        compute: bool,
    ) -> std::collections::HashSet<TrackId> {
        let ids: Vec<TrackId> = self.plan.iter().map(|t| t.id).collect();
        let ready = crate::stems::Separation::ready_now(config, models, db, &ids);
        for t in &mut self.plan {
            t.has_stems = ready.contains(&t.id);
        }
        // A stored analysis is filled as it is read, from the sources it has now.
        if let Some(stored) = &self.stored {
            let ids: Vec<TrackId> = self
                .plan
                .iter()
                .filter(|t| t.is_stored())
                .map(|t| t.id)
                .collect();
            stored.pin(&ids, &ready);
        }
        let lines =
            crate::stems::Separation::fill_activity(config, models, db, &mut self.plan, &ready);
        for (id, (spans, source)) in lines {
            self.vocal_lines.insert(id, spans);
            self.vocal_sources.insert(id, source);
        }
        // The mashup map among them (TX-07): stored pairs are read, the rest computed.
        let (fits, work) = crate::mashup::entries(config, models, db, &self.plan, None, || compute);
        if work.sides > 0 {
            tracing::info!(
                "mashup map: {} songs, {} pairs computed in {:.1} s, {} read, {} entries",
                work.sides,
                work.computed,
                work.seconds,
                work.read,
                fits.len()
            );
        }
        self.mashups = fits;
        self.mashup_work = work;
        ready
    }

    /// Adds `more` (a track already here keeps its analysis and takes its new place). Returns
    /// the ids that were not here.
    pub(crate) fn extend(&mut self, more: Tracks) -> Vec<TrackId> {
        if self.stored.is_none() {
            self.stored = more.stored.clone();
        }
        let mut added = Vec::new();
        for t in more.plan {
            let known = self.paths.contains_key(&t.id);
            // A track back in the folder may be in another place.
            if let Some(p) = more.paths.get(&t.id) {
                self.paths.insert(t.id, p.clone());
            }
            if let Some(m) = more.meta.get(&t.id) {
                self.meta.insert(t.id, m.clone());
            }
            if let Some(v) = more.vocal_lines.get(&t.id) {
                self.vocal_lines.insert(t.id, v.clone());
            }
            if let Some(v) = more.vocal_sources.get(&t.id) {
                self.vocal_sources.insert(t.id, *v);
            }
            if !known {
                added.push(t.id);
                self.plan.push(t);
            }
        }
        added
    }

    /// A track's vocal lines and where they came from, where a source knows them: held with
    /// the tracks, or read with its analysis (PF-06).
    pub(crate) fn vocals(&self, id: TrackId) -> Option<(Vec<(f64, f64)>, dj_server::VocalSource)> {
        if let (Some(lines), Some(source)) =
            (self.vocal_lines.get(&id), self.vocal_sources.get(&id))
        {
            return Some((lines.clone(), *source));
        }
        let (loaded, source) = self.stored.as_ref()?.read(id)?;
        Some((loaded.vocal_lines?.to_vec(), source?))
    }

    /// Display name of a track (its file name).
    pub(crate) fn name(&self, id: TrackId) -> String {
        self.paths
            .get(&id)
            .and_then(|p| p.file_stem())
            .map_or_else(|| id.to_string(), |n| n.to_string_lossy().into_owned())
    }

    /// The track whose file name starts with `query` (case-insensitive), if exactly one does.
    pub(crate) fn find(&self, query: &str) -> Result<TrackId, String> {
        let q = query.trim().to_lowercase();
        let mut hits: Vec<(String, TrackId)> = self
            .paths
            .keys()
            .map(|&id| (self.name(id).to_lowercase(), id))
            .filter(|(n, _)| n.starts_with(&q))
            .collect();
        hits.sort();
        if let Some((_, id)) = hits.iter().find(|(n, _)| *n == q) {
            return Ok(*id);
        }
        match hits.as_slice() {
            [(_, id)] => Ok(*id),
            [] => Err(format!("no track matches {query:?}")),
            _ => Err(format!(
                "{query:?} matches {} tracks: {}",
                hits.len(),
                hits.iter()
                    .take(5)
                    .map(|(n, _)| n.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }
}

/// Brings the library up to date for `dir` (analysis workers) and collects its playable
/// tracks. A track whose analysis failed for good is kept, without analysis (plain crossfades
/// only), if it decodes. While a set plays (`playing`), analysis runs in one worker at
/// background priority; otherwise in as many as the machine has room for, at utility priority
/// (ADR 0037).
pub(crate) fn tracks(
    dir: &Path,
    common: &Common,
    workers: Option<usize>,
    config: &Config,
    playing: bool,
    jobs: Option<crate::jobs::Scheduler>,
) -> anyhow::Result<Tracks> {
    // One spelling of the folder for scanning and for looking its tracks up again, whatever
    // path led here (`/var` and `/private/var` on macOS, symlinks).
    let canonical = dir
        .canonicalize()
        .with_context(|| format!("opening {}", dir.display()))?;
    let dir = canonical.as_path();
    crate::analyze::run(AnalyzeArgs {
        dir: dir.to_owned(),
        common: common.clone(),
        workers: if playing { Some(1) } else { workers },
        report: None,
        background: playing,
        jobs,
        queued: None,
        cancel: None,
        opening: None,
    })?;
    let db = common.db.clone().unwrap_or_else(crate::paths::default_db);
    let library = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
    if library.job_counts()?.queued > 0 {
        bail!("analysis did not finish; run `dj analyze` and look at its errors");
    }
    let rows = library
        .tracks_under(dir)?
        .into_iter()
        .filter_map(|row| Some((row.track_id, row.path, row.outcome?)));
    let mut tracks = playable(rows, config);
    if tracks.plan.is_empty() {
        bail!("no playable tracks under {}", dir.display());
    }
    // Tracks whose stems are stored and measured have them from the start (ST-04); the rest
    // arrive as the background job separates them.
    let models = crate::paths::models_dir(common.models.clone());
    tracks.mark_stems(config, &models, &db, true);
    Ok(tracks)
}

/// The playable tracks among `rows` (identity, file and stored outcome, in path order): a
/// complete analysis as it is, a failed one without analysis (plain crossfades only) if its
/// file decodes. Decoding a failed track's file to learn its length is slow: never call this
/// on the control loop.
pub(crate) fn playable(
    rows: impl IntoIterator<Item = (TrackId, PathBuf, AnalysisOutcome)>,
    config: &Config,
) -> Tracks {
    let decoder = file_decoder().clone();
    let sr = config.engine.sample_rate_hz;
    let mut plan = Vec::new();
    let mut paths = HashMap::new();
    for (track_id, path, outcome) in rows {
        let (analysis, duration_s) = match outcome {
            AnalysisOutcome::Complete(a) => {
                let d = a.duration_s;
                (Some(Arc::new(*a)), d)
            }
            AnalysisOutcome::Failed(_) => match TrackBuffer::load(&decoder, &path, sr) {
                Ok(t) => (None, t.frames() as f64 / f64::from(sr)),
                Err(e) => {
                    tracing::warn!("leaving out {}: {e}", path.display());
                    continue;
                }
            },
        };
        paths.insert(track_id, path);
        // `has_stems` and the vocal lines are set from the stem store by
        // `Tracks::mark_stems`.
        plan.push(PlanTrack::new(track_id, analysis, duration_s));
    }
    tracks_of(plan, paths, None)
}

/// The playable tracks among `rows` (identity, file and stored summary, in path order), as
/// [`playable`] makes them, but each keeping only its summary: its analysis is read from
/// `stored` when needed (PF-06, ADR 0054). What a live set plays from.
pub(crate) fn playable_stored(
    rows: impl IntoIterator<Item = (TrackId, PathBuf, dj_library::StoredSummary)>,
    config: &Config,
    stored: &Arc<crate::stored::StoredAnalyses>,
) -> Tracks {
    let decoder = file_decoder().clone();
    let sr = config.engine.sample_rate_hz;
    let mut plan = Vec::new();
    let mut paths = HashMap::new();
    for (track_id, path, summary) in rows {
        let track = match summary {
            dj_library::StoredSummary::Complete(s) => {
                let d = s.duration_s;
                let source: Arc<dyn dj_planner::AnalysisSource> = stored.clone();
                PlanTrack::stored(track_id, *s, d, source)
            }
            dj_library::StoredSummary::Failed => match TrackBuffer::load(&decoder, &path, sr) {
                Ok(t) => PlanTrack::new(track_id, None, t.frames() as f64 / f64::from(sr)),
                Err(e) => {
                    tracing::warn!("leaving out {}: {e}", path.display());
                    continue;
                }
            },
        };
        paths.insert(track_id, path);
        plan.push(track);
    }
    tracks_of(plan, paths, Some(Arc::clone(stored)))
}

/// `plan` with its files and what is shown of each.
fn tracks_of(
    plan: Vec<PlanTrack>,
    paths: HashMap<TrackId, PathBuf>,
    stored: Option<Arc<crate::stored::StoredAnalyses>>,
) -> Tracks {
    let meta = plan
        .iter()
        .map(|t| {
            let tags = t.summary();
            let meta = TrackMeta {
                title: tags.and_then(|g| g.title.clone()),
                artist: tags.and_then(|g| g.artist.clone()),
                duration_s: t.duration_s,
            };
            (t.id, meta)
        })
        .collect();
    Tracks {
        plan,
        paths,
        meta,
        // Filled with the stems by `Tracks::mark_stems`.
        vocal_lines: HashMap::new(),
        vocal_sources: HashMap::new(),
        mashups: Vec::new(),
        mashup_work: crate::mashup::MapWork::default(),
        stored,
    }
}

/// What the loader hands back.
enum Loaded {
    /// A track's mix, or why it could not be decoded.
    Track(TrackId, Result<TrackBuffer, String>),
    /// A track's stem windows (those asked for), or why they could not be read.
    Stems(TrackId, Result<StemBuffers, String>),
}

/// Where a track's stems are read from: the stem store and the separator's id (ST-04).
#[derive(Clone, Debug)]
pub(crate) struct StemSource {
    /// The stem store.
    pub(crate) store: dj_library::FsStemStore,
    /// The separator whose stems are read.
    pub(crate) separator: String,
}

impl StemSource {
    /// The configured separator's stems beside the library `db`, if the build has a
    /// separator.
    pub(crate) fn of(config: &Config, models: &Path, db: &Path) -> Option<Self> {
        let separator = crate::stems::separator_id(config, models).ok()?;
        Some(Self {
            store: crate::stems::store_for(db),
            separator,
        })
    }

    /// Loads a track's stems over spans of it for an offline render (TX-06: `dj audit`, the
    /// audition), as the live loader does (ST-05): `None` for a track without stored stems.
    pub(crate) fn load(
        &self,
        id: TrackId,
        mix: &TrackBuffer,
        spans: &[(u64, u64)],
        sample_rate_hz: u32,
    ) -> Result<Option<StemBuffers>, dj_engine::EngineError> {
        if !self.store.contains(id, &self.separator) {
            return Ok(None);
        }
        load_stem_windows(id, mix, self, spans, sample_rate_hz)
            .map(Some)
            .map_err(dj_engine::EngineError::Load)
    }
}

/// What the loader is asked.
enum LoadRequest {
    /// A track's mix, from its file.
    Track(TrackId, PathBuf),
    /// Spans of a track's stems (ST-05), with its loaded mix (`other` is derived from it).
    Stems {
        id: TrackId,
        mix: Arc<TrackBuffer>,
        source: StemSource,
        windows: Vec<(u64, u64)>,
    },
}

/// The spans of a track's stems the timeline plays (ST-05).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StemNeed {
    /// The track.
    pub(crate) id: TrackId,
    /// Its spans, merged, in track order.
    pub(crate) spans: Vec<dj_engine::StemSpan>,
}

/// Stems a window needs per frame: four stereo `f32` buffers.
const STEM_BYTES_PER_FRAME: u64 = 4 * 2 * 4;

/// Decoded tracks kept in memory: exactly those the engine's timeline needs, with their stems
/// over the windows the timeline plays them (ST-05). Decoding runs on a loader thread (TR-15),
/// so a long file never stalls the control loop: it asks with [`MediaCache::request`] and
/// collects with [`MediaCache::poll`].
pub(crate) struct MediaCache {
    media: MediaLibrary,
    paths: HashMap<TrackId, PathBuf>,
    sample_rate_hz: u32,
    /// Tracks asked of the loader and not back yet.
    in_flight: BTreeSet<TrackId>,
    /// Tracks whose stems were asked of the loader and are not back yet.
    stems_in_flight: BTreeSet<TrackId>,
    to_loader: std::sync::mpsc::Sender<LoadRequest>,
    from_loader: std::sync::mpsc::Receiver<Loaded>,
    /// Where stems are read from, when the set has a separator.
    stem_source: Option<StemSource>,
    /// The stem windows the timeline plays, in the order they are needed.
    want_stems: Vec<StemNeed>,
    /// The byte budget for stem windows (`engine.memory.stems_mb`).
    stems_budget: u64,
    /// Tracks whose stems are not used this set: they could not be read, would not fit the
    /// budget or could not be ready in time. Reported once through
    /// [`MediaCache::take_unusable_stems`]; the set replans them without stems.
    stems_failed: BTreeSet<TrackId>,
    /// Tracks newly in `stems_failed`, not yet reported.
    stems_unusable: Vec<TrackId>,
}

/// Where the loader keeps the waveforms it makes (ADR 0028).
#[derive(Clone, Debug)]
pub(crate) struct WaveformStore {
    /// The library database.
    pub(crate) db: PathBuf,
    /// The engine settings the waveform's bands follow.
    pub(crate) engine: dj_core::config::EngineConfig,
    /// Frames per point.
    pub(crate) frames_per_point: u32,
}

impl WaveformStore {
    /// The key waveforms are stored under.
    pub(crate) fn key(&self) -> String {
        dj_engine::waveform::waveform_key(&self.engine, self.frames_per_point)
    }

    /// Makes and stores `track`'s waveform unless it is stored already. Errors are logged:
    /// a waveform is never worth failing a load for.
    fn ensure(&self, lib: &mut Option<dj_library::Library>, id: TrackId, track: &TrackBuffer) {
        if lib.is_none() {
            *lib = dj_library::Library::open(&self.db)
                .map_err(|e| tracing::warn!("waveforms: {e}"))
                .ok();
        }
        let Some(lib) = lib.as_mut() else { return };
        let key = self.key();
        if matches!(lib.waveform(id, &key), Ok(Some(_))) {
            return;
        }
        let w = dj_engine::waveform::waveform(track, &self.engine, self.frames_per_point);
        if let Err(e) = lib.store_waveform(id, &key, &w.to_bytes()) {
            tracing::warn!("storing a waveform: {e}");
        }
    }
}

impl MediaCache {
    pub(crate) fn new(
        paths: HashMap<TrackId, PathBuf>,
        sample_rate_hz: u32,
        waveforms: Option<WaveformStore>,
    ) -> Self {
        let (to_loader, requests) = std::sync::mpsc::channel::<LoadRequest>();
        let (results, from_loader) = std::sync::mpsc::channel::<Loaded>();
        // Ends when the cache (the request sender) is dropped.
        std::thread::spawn(move || {
            let mut lib = None;
            while let Ok(request) = requests.recv() {
                let loaded = match request {
                    LoadRequest::Track(id, path) => {
                        let loaded = TrackBuffer::load(file_decoder(), &path, sample_rate_hz)
                            .map_err(|e| format!("{}: {e}", path.display()));
                        // Made once per track (the first time it is ever loaded), before it is
                        // handed over: about a fifth of a second for a four-minute song, well
                        // ahead of need.
                        if let (Ok(track), Some(store)) = (&loaded, &waveforms) {
                            store.ensure(&mut lib, id, track);
                        }
                        Loaded::Track(id, loaded)
                    }
                    LoadRequest::Stems {
                        id,
                        mix,
                        source,
                        windows,
                    } => Loaded::Stems(
                        id,
                        load_stem_windows(id, &mix, &source, &windows, sample_rate_hz),
                    ),
                };
                if results.send(loaded).is_err() {
                    break;
                }
            }
        });
        Self {
            media: MediaLibrary::new(),
            paths,
            sample_rate_hz,
            in_flight: BTreeSet::new(),
            stems_in_flight: BTreeSet::new(),
            to_loader,
            from_loader,
            stem_source: None,
            want_stems: Vec::new(),
            stems_budget: u64::MAX,
            stems_failed: BTreeSet::new(),
            stems_unusable: Vec::new(),
        }
    }

    /// Reads stems from `source` for the windows [`MediaCache::want_stems`] names (ST-04),
    /// within `budget_bytes` at once (ST-05).
    pub(crate) fn set_stem_source(&mut self, source: StemSource, budget_bytes: u64) {
        self.stem_source = Some(source);
        self.stems_budget = budget_bytes;
    }

    /// The stem windows the timeline plays, at output sample `now`. Spans the timeline has
    /// played past are dropped. Tracks whose windows would take the stems past their byte
    /// budget (counted in the order they are needed), or whose stems are needed within
    /// `ready_margin` samples and are not loaded, are given up for the set (reported by
    /// [`MediaCache::take_unusable_stems`]); a track whose stems cannot be read plays from
    /// its mix meanwhile (the engine ignores its stem lanes).
    pub(crate) fn want_stems(&mut self, mut needs: Vec<StemNeed>, now: u64, ready_margin: u64) {
        for n in &mut needs {
            n.spans.retain(|s| s.needed_until >= now);
        }
        needs.retain(|n| !n.spans.is_empty() && !self.stems_failed.contains(&n.id));
        let first = |n: &StemNeed| n.spans.iter().map(|s| s.needed_from).min();
        needs.sort_by_key(|n| (first(n), n.id));
        let mut bytes = 0u64;
        let mut give_up = Vec::new();
        for n in &needs {
            bytes += n
                .spans
                .iter()
                .map(|s| (s.end - s.start) * STEM_BYTES_PER_FRAME)
                .sum::<u64>();
            let late = n
                .spans
                .iter()
                .any(|s| s.needed_from <= now + ready_margin && !self.covered(n.id, s));
            if self.stem_source.is_some() && (bytes > self.stems_budget || late) {
                tracing::info!(
                    "stems of {} not used: {}",
                    n.id,
                    if late {
                        "not loaded in time"
                    } else {
                        "over the stem budget"
                    }
                );
                give_up.push(n.id);
            }
        }
        for id in give_up {
            self.give_up_stems(id);
        }
        needs.retain(|n| !self.stems_failed.contains(&n.id));
        self.want_stems = needs;
    }

    /// Stops using `id`'s stems this set.
    fn give_up_stems(&mut self, id: TrackId) {
        if self.stems_failed.insert(id) {
            self.stems_unusable.push(id);
        }
    }

    /// Tracks whose stems were given up since the last call: the set replans them without.
    pub(crate) fn take_unusable_stems(&mut self) -> Vec<TrackId> {
        std::mem::take(&mut self.stems_unusable)
    }

    /// Whether `id`'s loaded stems hold `span` (as far as the track goes).
    fn covered(&self, id: TrackId, span: &dj_engine::StemSpan) -> bool {
        let (Some(stems), Some(mix)) = (self.media.get_stems(&id), self.media.get(&id)) else {
            return false;
        };
        let end = span.end.min(mix.frames() as u64);
        span.start >= end || stems.covers(span.start, end)
    }

    /// The stem windows `id` should have loaded and does not (yet).
    fn missing_stems(&self, id: TrackId) -> Vec<(u64, u64)> {
        if self.stem_source.is_none() || self.stems_failed.contains(&id) {
            return Vec::new();
        }
        self.want_stems
            .iter()
            .filter(|n| n.id == id)
            .flat_map(|n| &n.spans)
            .filter(|s| !self.covered(id, s))
            .map(|s| (s.start, s.end))
            .collect()
    }

    /// Whether a loaded window still serves a span the timeline plays.
    fn still_wanted(&self, id: TrackId, window: &StemWindow) -> bool {
        let end = window.start + window.frames();
        self.want_stems
            .iter()
            .filter(|n| n.id == id)
            .flat_map(|n| &n.spans)
            .any(|s| s.start < end && window.start < s.end)
    }

    /// Drops loaded stem windows the timeline no longer plays (shared windows: nothing is
    /// copied; the engine lets go of its own when its next timeline arrives).
    fn trim_stems(&mut self) {
        for id in self.media.with_stems() {
            let Some(stems) = self.media.get_stems(&id) else {
                continue;
            };
            let keep: Vec<Arc<StemWindow>> = stems
                .windows
                .iter()
                .filter(|w| self.still_wanted(id, w))
                .cloned()
                .collect();
            if keep.is_empty() {
                self.media.remove_stems(&id);
            } else if keep.len() < stems.windows.len() {
                self.media.insert_stems(id, StemBuffers::from_shared(keep));
            }
        }
    }

    /// Asks the loader for what `wanted` lists and is neither loaded nor on its way, and for
    /// the stem windows of loaded tracks that lack them; drops what it does not list. Returns
    /// at once. A track without a file is returned as failed.
    pub(crate) fn request(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let want: BTreeSet<TrackId> = wanted.iter().copied().collect();
        self.media.retain(|id| want.contains(id));
        self.trim_stems();
        let mut failed = Vec::new();
        for &id in &want {
            if self.media.contains(&id) || self.in_flight.contains(&id) {
                continue;
            }
            match self.paths.get(&id) {
                Some(path)
                    if self
                        .to_loader
                        .send(LoadRequest::Track(id, path.clone()))
                        .is_ok() =>
                {
                    self.in_flight.insert(id);
                }
                Some(path) => {
                    // The loader is gone (it never panics on a bad file): decode here.
                    match TrackBuffer::load(file_decoder(), path, self.sample_rate_hz) {
                        Ok(track) => self.media.insert(id, track),
                        Err(e) => failed.push((id, format!("{}: {e}", path.display()))),
                    }
                }
                None => failed.push((id, "no file for this track".to_owned())),
            }
        }
        self.request_stems(&want);
        failed
    }

    /// Asks the loader for the stem windows of the loaded tracks in `want` that lack them.
    fn request_stems(&mut self, want: &BTreeSet<TrackId>) {
        let asks: Vec<(TrackId, Vec<(u64, u64)>)> = want
            .iter()
            .filter(|id| !self.stems_in_flight.contains(id) && !self.in_flight.contains(id))
            .map(|&id| (id, self.missing_stems(id)))
            .filter(|(_, w)| !w.is_empty())
            .collect();
        for (id, windows) in asks {
            let (Some(mix), Some(source)) = (self.media.get(&id), self.stem_source.clone()) else {
                continue;
            };
            let request = LoadRequest::Stems {
                id,
                mix,
                source,
                windows,
            };
            if self.to_loader.send(request).is_ok() {
                self.stems_in_flight.insert(id);
            } else {
                self.give_up_stems(id);
            }
        }
    }

    /// Waits for everything asked of the loader.
    fn wait(&mut self, failed: &mut Vec<(TrackId, String)>) {
        while !self.in_flight.is_empty() || !self.stems_in_flight.is_empty() {
            match self.from_loader.recv() {
                Ok(loaded) => self.take(loaded, failed),
                Err(_) => {
                    self.in_flight.clear();
                    self.stems_in_flight.clear();
                }
            }
        }
    }

    /// Takes what the loader has finished. Returns the tracks that could not be loaded.
    pub(crate) fn poll(&mut self) -> Vec<(TrackId, String)> {
        let mut failed = Vec::new();
        while let Ok(loaded) = self.from_loader.try_recv() {
            self.take(loaded, &mut failed);
        }
        failed
    }

    /// Puts what the loader returned in place.
    fn take(&mut self, loaded: Loaded, failed: &mut Vec<(TrackId, String)>) {
        match loaded {
            Loaded::Track(id, Ok(track)) => {
                self.in_flight.remove(&id);
                self.media.insert(id, track);
            }
            Loaded::Track(id, Err(why)) => {
                self.in_flight.remove(&id);
                failed.push((id, why));
            }
            Loaded::Stems(id, result) => {
                self.stems_in_flight.remove(&id);
                match result {
                    // Only while the track is still held; beside the windows it has that
                    // are still played and not inside a new one.
                    Ok(new) if self.media.contains(&id) => {
                        let inside = |w: &StemWindow| new.covers(w.start, w.start + w.frames());
                        let mut windows = new.windows.clone();
                        if let Some(old) = self.media.get_stems(&id) {
                            windows.extend(
                                old.windows
                                    .iter()
                                    .filter(|w| self.still_wanted(id, w) && !inside(w))
                                    .cloned(),
                            );
                        }
                        self.media
                            .insert_stems(id, StemBuffers::from_shared(windows));
                    }
                    Ok(_) => {}
                    Err(why) => {
                        tracing::warn!("stems of {id}: {why}");
                        self.give_up_stems(id);
                    }
                }
            }
        }
    }

    /// Whether every track in `ids` is loaded, none of them is being loaded, and none waits
    /// for its stem windows.
    pub(crate) fn has_all(&self, ids: impl IntoIterator<Item = TrackId>) -> bool {
        ids.into_iter().all(|id| {
            self.media.contains(&id)
                && !self.in_flight.contains(&id)
                && self.missing_stems(id).is_empty()
        })
    }

    /// Loads what `wanted` lists and is missing (with the stem windows it needs), waiting for
    /// it; drops what it does not list. Returns the tracks that could not be loaded (file gone
    /// or unreadable), with why; the caller stops planning them. Never fails as a whole: one
    /// bad file must not end a set. For start-up and offline use; the live loop uses
    /// `request` and `poll`.
    pub(crate) fn ensure(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let mut failed = self.request(wanted);
        self.wait(&mut failed);
        // The mixes are in: their stem windows.
        let want: BTreeSet<TrackId> = wanted.iter().copied().collect();
        self.request_stems(&want);
        self.wait(&mut failed);
        // Anything that came back for a track no longer wanted is dropped again.
        self.media.retain(|id| want.contains(id));
        failed
    }

    pub(crate) fn media(&self) -> &MediaLibrary {
        &self.media
    }

    /// Learns where tracks that joined the set are (PF-03).
    pub(crate) fn add_paths(&mut self, paths: impl IntoIterator<Item = (TrackId, PathBuf)>) {
        self.paths.extend(paths);
    }
}

/// Track frames `[start, end)` of each window of `id`'s stored stems at the engine rate,
/// decoding only those spans of the stored files (ST-05): vocals, drums and bass from the
/// store, `other` as the mix minus those three, so the four sum to the mix over each window.
fn load_stem_windows(
    id: TrackId,
    mix: &TrackBuffer,
    source: &StemSource,
    windows: &[(u64, u64)],
    sample_rate_hz: u32,
) -> Result<StemBuffers, String> {
    use dj_core::stems::Stem;
    let stored = source
        .store
        .stored(id, &source.separator)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no stems stored".to_owned())?;
    let frames = mix.frames() as u64;
    let expected = TrackBuffer::frames_at(stored.frames, stored.sample_rate_hz, sample_rate_hz);
    if expected.abs_diff(frames) > 1 {
        return Err(format!(
            "stored for {} frames at {} Hz ({expected} at the engine rate); the file has {frames}",
            stored.frames, stored.sample_rate_hz
        ));
    }
    let slot = |s: Stem| Stem::ALL.iter().position(|x| *x == s).unwrap_or(0);
    let mut out = Vec::with_capacity(windows.len());
    for &(start, end) in windows {
        let end = end.min(frames);
        if start >= end {
            continue;
        }
        let (a, b) = (start as usize, end as usize);
        let n = b - a;
        let mut other = TrackBuffer {
            left: mix.left[a..b].to_vec(),
            right: mix.right[a..b].to_vec(),
        };
        let mut window = StemWindow {
            start,
            stems: Default::default(),
        };
        for (stem, path, scale) in &stored.files {
            let mut buf =
                TrackBuffer::load_window(file_decoder(), path, sample_rate_hz, start, end)
                    .map_err(|e| e.to_string())?;
            // Within its capacity (the window's length): never moved.
            buf.left.resize(n, 0.0);
            buf.right.resize(n, 0.0);
            for (ch, rest) in [
                (&mut buf.left, &mut other.left),
                (&mut buf.right, &mut other.right),
            ] {
                for (v, r) in ch.iter_mut().zip(rest.iter_mut()) {
                    *v *= *scale;
                    *r -= *v;
                }
            }
            window.stems[slot(*stem)] = Some(buf);
        }
        window.stems[slot(Stem::Other)] = Some(other);
        out.push(window);
    }
    Ok(StemBuffers::from_windows(out))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::print_stdout)]
mod tests {
    use dj_core::decode::Decoder;
    use dj_core::stems::{Stem, StemStore};
    use dj_fixtures::{WavFormat, catalog, render, write_fixture};

    use super::*;

    fn residual_db(a: &[f32], b: &[f32]) -> f64 {
        let worst = a
            .iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        20.0 * f64::from(worst).max(1e-12).log10()
    }

    /// ST-05: windows of a track's stored stems, read without loading them whole: the four sum
    /// to the mix over each window, and each stored stem equals the same span of the whole
    /// load.
    #[test]
    fn stem_windows_sum_to_the_mix_and_match_the_whole_load() {
        let tmp = tempfile::tempdir().unwrap();
        let spec = catalog()
            .into_iter()
            .find(|s| s.name == "house_124_am")
            .unwrap();
        let rendered = render(&spec);
        let path = write_fixture(tmp.path(), &rendered, WavFormat::Pcm16).unwrap();
        let id = TrackId(dj_core::ids::Digest::of_bytes(b"house"));
        let source = StemSource {
            store: dj_library::FsStemStore::new(tmp.path().join("store")),
            separator: "folder:1".into(),
        };
        source
            .store
            .save(id, &source.separator, &rendered.stems)
            .unwrap();
        let sr = 48_000;
        let mix = TrackBuffer::load(file_decoder(), &path, sr).unwrap();
        let frames = mix.frames() as u64;
        println!(
            "{} Hz file, {frames} frames at {sr} Hz",
            rendered.stems.sample_rate_hz
        );
        let windows = [
            (sr as u64, 5 * sr as u64),
            (frames - 3 * sr as u64, frames + 999),
        ];
        let got = load_stem_windows(id, &mix, &source, &windows, sr).unwrap();
        assert_eq!(got.windows.len(), 2);
        // The whole load, as ST-04 made it.
        let decoded = file_decoder().decode(&path).unwrap();
        let whole = source
            .store
            .load(
                id,
                &source.separator,
                decoded.sample_rate_hz,
                &decoded.channels,
            )
            .unwrap()
            .unwrap();
        let whole = StemBuffers::from_audio(&whole, sr).unwrap();
        let whole = &whole.windows[0];
        for (k, w) in got.windows.iter().enumerate() {
            let (a, n) = (w.start as usize, w.frames() as usize);
            assert_eq!(w.start, windows[k].0);
            assert_eq!(w.start + w.frames(), windows[k].1.min(frames));
            let mut sum = vec![0.0f32; n];
            for stem in w.stems.iter().flatten() {
                for (s, v) in sum.iter_mut().zip(&stem.left) {
                    *s += v;
                }
            }
            let r = residual_db(&sum, &mix.left[a..a + n]);
            println!("window {k}: the four against the mix {r:.1} dB");
            assert!(r < -90.0, "{r:.1} dB");
            if k == 0 {
                for stem in [Stem::Drums, Stem::Bass, Stem::Vocals] {
                    let i = Stem::ALL.iter().position(|s| *s == stem).unwrap();
                    let (Some(part), Some(all)) = (&w.stems[i], &whole.stems[i]) else {
                        panic!("{stem:?} missing");
                    };
                    let r = residual_db(&part.left, &all.left[a..a + n]);
                    println!("window {k}: {stem:?} against the whole load {r:.1} dB");
                    assert!(r < -120.0, "{r:.1} dB");
                }
            }
        }
        // Nothing stored: an error, so the set plays it without stems.
        let other = TrackId(dj_core::ids::Digest::of_bytes(b"none"));
        assert!(load_stem_windows(other, &mix, &source, &windows, sr).is_err());
    }

    /// ST-05: the stem budget (500 MB by default) holds a 64-bar passage at 128 BPM for two
    /// songs; past the budget, and when stems are not loaded a second before they play, a
    /// track's stems are given up (once) and the rest are kept.
    #[test]
    fn the_stem_budget_and_the_ready_time_give_stems_up() {
        let sr = 48_000u64;
        let budget =
            u64::from(dj_core::config::Config::default().engine.memory.stems_mb) * 1_000_000;
        let mut cache = MediaCache::new(HashMap::new(), sr as u32, None);
        cache.set_stem_source(
            StemSource {
                store: dj_library::FsStemStore::new("/nonexistent"),
                separator: "folder:1".into(),
            },
            budget,
        );
        // 64 bars of 4 beats at 128 BPM: 120 s, plus the 2 s margins.
        let passage = (64.0 * 4.0 * 60.0 / 128.0 + 4.0) * sr as f64;
        let need = |name: &str, from_s: u64, seconds: f64| StemNeed {
            id: TrackId(dj_core::ids::Digest::of_bytes(name.as_bytes())),
            spans: vec![dj_engine::StemSpan {
                start: 0,
                end: seconds as u64,
                needed_from: from_s * sr,
                needed_until: from_s * sr + seconds as u64,
            }],
        };
        let (a, b, c) = (
            need("a", 60, passage),
            need("b", 60, passage),
            need("c", 200, passage),
        );
        cache.want_stems(vec![a.clone(), b.clone()], 0, sr);
        assert!(
            cache.take_unusable_stems().is_empty(),
            "two songs' 64 bars fit"
        );
        // A third song's passage after them does not: it is given up, the first two stay.
        cache.want_stems(vec![a.clone(), b.clone(), c.clone()], 0, sr);
        assert_eq!(cache.take_unusable_stems(), vec![c.id]);
        cache.want_stems(vec![a.clone(), b.clone(), c.clone()], 0, sr);
        assert!(cache.take_unusable_stems().is_empty(), "reported once");
        // Not loaded a second before they play: given up.
        cache.want_stems(vec![a.clone(), b.clone()], 59 * sr + 1, sr);
        let mut late = cache.take_unusable_stems();
        late.sort();
        let mut both = vec![a.id, b.id];
        both.sort();
        assert_eq!(late, both);
    }
}

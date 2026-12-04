//! The playable library of a folder, and a cache of decoded tracks.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use dj_analysis::decode::file_decoder;
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_engine::{MediaLibrary, StemBuffers, TrackBuffer};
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
    /// analyses. Returns the tracks with stems.
    pub(crate) fn mark_stems(
        &mut self,
        config: &Config,
        models: &Path,
        db: &Path,
    ) -> std::collections::HashSet<TrackId> {
        let ids: Vec<TrackId> = self.plan.iter().map(|t| t.id).collect();
        let ready = crate::stems::Separation::ready_now(config, models, db, &ids);
        for t in &mut self.plan {
            t.has_stems = ready.contains(&t.id);
        }
        let lines =
            crate::stems::Separation::fill_activity(config, models, db, &mut self.plan, &ready);
        self.vocal_lines.extend(lines);
        ready
    }

    /// Adds `more` (a track already here keeps its analysis and takes its new place). Returns
    /// the ids that were not here.
    pub(crate) fn extend(&mut self, more: Tracks) -> Vec<TrackId> {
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
            if !known {
                added.push(t.id);
                self.plan.push(t);
            }
        }
        added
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
    tracks.mark_stems(config, &models, &db);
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
        plan.push(PlanTrack {
            // Set from the stem store by `Tracks::mark_stems`.
            has_stems: false,
            id: track_id,
            analysis,
            duration_s,
        });
    }
    let meta = plan
        .iter()
        .map(|t| {
            let tags = t.analysis.as_ref().map(|a| &a.tags);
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
    }
}

/// A decoded track, or why it could not be, and its stems when they were asked for and could
/// be loaded.
type Loaded = (TrackId, Result<TrackBuffer, String>, Option<StemBuffers>);

/// Where a track's stems are read from: the stem store and the separator's id (ST-04).
#[derive(Clone, Debug)]
pub(crate) struct StemSource {
    /// The stem store.
    pub(crate) store: dj_library::FsStemStore,
    /// The separator whose stems are read.
    pub(crate) separator: String,
}

/// What the loader is asked: a track, its file, and where to read its stems if they are
/// wanted.
type LoadRequest = (TrackId, PathBuf, Option<StemSource>);

/// Decoded tracks kept in memory: exactly those the engine's timeline needs. Decoding runs on
/// a loader thread (TR-15), so a long file never stalls the control loop: it asks with
/// [`MediaCache::request`] and collects with [`MediaCache::poll`].
pub(crate) struct MediaCache {
    media: MediaLibrary,
    paths: HashMap<TrackId, PathBuf>,
    sample_rate_hz: u32,
    /// Tracks asked of the loader and not back yet.
    in_flight: BTreeSet<TrackId>,
    to_loader: std::sync::mpsc::Sender<LoadRequest>,
    from_loader: std::sync::mpsc::Receiver<Loaded>,
    /// Where stems are read from, when the set has a separator.
    stem_source: Option<StemSource>,
    /// Tracks whose stems the timeline plays (a clip with stem lanes): loaded with them.
    want_stems: BTreeSet<TrackId>,
    /// Tracks whose stems could not be loaded: they play from the mix.
    stems_failed: BTreeSet<TrackId>,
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
            while let Ok((id, path, stems)) = requests.recv() {
                let (loaded, stems) = match stems {
                    Some(source) => load_with_stems(id, &path, sample_rate_hz, &source),
                    None => (
                        TrackBuffer::load(file_decoder(), &path, sample_rate_hz)
                            .map_err(|e| format!("{}: {e}", path.display())),
                        None,
                    ),
                };
                // Made once per track (the first time it is ever loaded), before it is handed
                // over: about a fifth of a second for a four-minute song, well ahead of need.
                if let (Ok(track), Some(store)) = (&loaded, &waveforms) {
                    store.ensure(&mut lib, id, track);
                }
                if results.send((id, loaded, stems)).is_err() {
                    break;
                }
            }
        });
        Self {
            media: MediaLibrary::new(),
            paths,
            sample_rate_hz,
            in_flight: BTreeSet::new(),
            to_loader,
            from_loader,
            stem_source: None,
            want_stems: BTreeSet::new(),
            stems_failed: BTreeSet::new(),
        }
    }

    /// Reads stems from `source` for the tracks [`MediaCache::want_stems`] names (ST-04).
    pub(crate) fn set_stem_source(&mut self, source: StemSource) {
        self.stem_source = Some(source);
    }

    /// The tracks whose stems the timeline plays. A track loaded without them is loaded again
    /// with them; one whose stems cannot be read plays from its mix (the engine ignores its
    /// stem lanes).
    pub(crate) fn want_stems(&mut self, ids: impl IntoIterator<Item = TrackId>) {
        self.want_stems = ids.into_iter().collect();
    }

    /// Whether `id` should be loaded with its stems and is not (yet).
    fn missing_stems(&self, id: TrackId) -> bool {
        self.stem_source.is_some()
            && self.want_stems.contains(&id)
            && !self.stems_failed.contains(&id)
            && self.media.get_stems(&id).is_none()
    }

    /// Asks the loader for what `wanted` lists and is neither loaded nor on its way; drops
    /// what it does not list. Returns at once. A track without a file is returned as failed.
    pub(crate) fn request(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let want: BTreeSet<TrackId> = wanted.iter().copied().collect();
        self.media.retain(|id| want.contains(id));
        let mut failed = Vec::new();
        for id in want {
            if (self.media.contains(&id) && !self.missing_stems(id)) || self.in_flight.contains(&id)
            {
                continue;
            }
            let stems = self
                .missing_stems(id)
                .then(|| self.stem_source.clone())
                .flatten();
            match self.paths.get(&id) {
                Some(path) if self.to_loader.send((id, path.clone(), stems)).is_ok() => {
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
        failed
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
    fn take(&mut self, (id, loaded, stems): Loaded, failed: &mut Vec<(TrackId, String)>) {
        self.in_flight.remove(&id);
        let asked_stems = self.missing_stems(id);
        match loaded {
            Ok(track) => {
                self.media.insert(id, track);
                match stems {
                    Some(s) => self.media.insert_stems(id, s),
                    // Asked for and not read: not asked again this set.
                    None if asked_stems => {
                        self.stems_failed.insert(id);
                    }
                    None => {}
                }
            }
            Err(why) => failed.push((id, why)),
        }
    }

    /// Whether every track in `ids` is loaded, none of them is being loaded again (with its
    /// stems), and none waits for its stems.
    pub(crate) fn has_all(&self, ids: impl IntoIterator<Item = TrackId>) -> bool {
        ids.into_iter().all(|id| {
            self.media.contains(&id) && !self.in_flight.contains(&id) && !self.missing_stems(id)
        })
    }

    /// Loads what `wanted` lists and is missing, waiting for it; drops what it does not list.
    /// Returns the tracks that could not be loaded (file gone or unreadable), with why; the
    /// caller stops planning them. Never fails as a whole: one bad file must not end a set.
    /// For start-up and offline use; the live loop uses `request` and `poll`.
    pub(crate) fn ensure(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let mut failed = self.request(wanted);
        while !self.in_flight.is_empty() {
            match self.from_loader.recv() {
                Ok(loaded) => self.take(loaded, &mut failed),
                Err(_) => break,
            }
        }
        // Anything that came back for a track no longer wanted is dropped again.
        let want: BTreeSet<TrackId> = wanted.iter().copied().collect();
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

/// Decodes `path` once for the engine (resampled) and for its stems (at the file's rate, as
/// they are stored): the mix, and the four stems at the engine rate if they can be read.
fn load_with_stems(
    id: TrackId,
    path: &Path,
    sample_rate_hz: u32,
    source: &StemSource,
) -> (Result<TrackBuffer, String>, Option<StemBuffers>) {
    use dj_core::decode::Decoder;
    use dj_core::stems::StemStore;
    let decoded = match file_decoder().decode(path) {
        Ok(d) => d,
        Err(e) => return (Err(format!("{}: {e}", path.display())), None),
    };
    let track = match TrackBuffer::from_decoded(&decoded, sample_rate_hz) {
        Ok(t) => t,
        Err(e) => return (Err(format!("{}: {e}", path.display())), None),
    };
    let stems = match source.store.load(
        id,
        &source.separator,
        decoded.sample_rate_hz,
        &decoded.channels,
    ) {
        Ok(Some(audio)) => {
            drop(decoded);
            StemBuffers::from_audio(&audio, sample_rate_hz)
                .map_err(|e| tracing::warn!("stems of {}: {e}", path.display()))
                .ok()
        }
        Ok(None) => None,
        Err(e) => {
            tracing::warn!("stems of {}: {e}", path.display());
            None
        }
    };
    (Ok(track), stems)
}

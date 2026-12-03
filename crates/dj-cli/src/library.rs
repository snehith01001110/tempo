//! The playable library of a folder, and a cache of decoded tracks.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use dj_analysis::decode::SymphoniaDecoder;
use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_engine::{MediaLibrary, TrackBuffer};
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
    })?;
    let db = common.db.clone().unwrap_or_else(crate::paths::default_db);
    let library = Library::open(&db).with_context(|| format!("opening {}", db.display()))?;
    if library.job_counts()?.queued > 0 {
        bail!("analysis did not finish; run `dj analyze` and look at its errors");
    }
    let decoder = SymphoniaDecoder;
    let sr = config.engine.sample_rate_hz;
    let mut plan = Vec::new();
    let mut paths = HashMap::new();
    for row in library.tracks_under(dir)? {
        let (analysis, duration_s) = match row.outcome {
            Some(AnalysisOutcome::Complete(a)) => {
                let d = a.duration_s;
                (Some(Arc::new(*a)), d)
            }
            Some(AnalysisOutcome::Failed(_)) => match TrackBuffer::load(&decoder, &row.path, sr) {
                Ok(t) => (None, t.frames() as f64 / f64::from(sr)),
                Err(e) => {
                    tracing::warn!("leaving out {}: {e}", row.path.display());
                    continue;
                }
            },
            None => continue,
        };
        paths.insert(row.track_id, row.path);
        plan.push(PlanTrack {
            has_stems: false,
            id: row.track_id,
            analysis,
            duration_s,
        });
    }
    if plan.is_empty() {
        bail!("no playable tracks under {}", dir.display());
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
    Ok(Tracks { plan, paths, meta })
}

/// A decoded track, or why it could not be.
type Loaded = (TrackId, Result<TrackBuffer, String>);

/// Decoded tracks kept in memory: exactly those the engine's timeline needs. Decoding runs on
/// a loader thread (TR-15), so a long file never stalls the control loop: it asks with
/// [`MediaCache::request`] and collects with [`MediaCache::poll`].
pub(crate) struct MediaCache {
    media: MediaLibrary,
    paths: HashMap<TrackId, PathBuf>,
    sample_rate_hz: u32,
    /// Tracks asked of the loader and not back yet.
    in_flight: BTreeSet<TrackId>,
    to_loader: std::sync::mpsc::Sender<(TrackId, PathBuf)>,
    from_loader: std::sync::mpsc::Receiver<Loaded>,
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
        let (to_loader, requests) = std::sync::mpsc::channel::<(TrackId, PathBuf)>();
        let (results, from_loader) = std::sync::mpsc::channel::<Loaded>();
        // Ends when the cache (the request sender) is dropped.
        std::thread::spawn(move || {
            let mut lib = None;
            while let Ok((id, path)) = requests.recv() {
                let loaded = TrackBuffer::load(&SymphoniaDecoder, &path, sample_rate_hz)
                    .map_err(|e| format!("{}: {e}", path.display()));
                // Made once per track (the first time it is ever loaded), before it is handed
                // over: about a fifth of a second for a four-minute song, well ahead of need.
                if let (Ok(track), Some(store)) = (&loaded, &waveforms) {
                    store.ensure(&mut lib, id, track);
                }
                if results.send((id, loaded)).is_err() {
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
        }
    }

    /// Asks the loader for what `wanted` lists and is neither loaded nor on its way; drops
    /// what it does not list. Returns at once. A track without a file is returned as failed.
    pub(crate) fn request(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let want: BTreeSet<TrackId> = wanted.iter().copied().collect();
        self.media.retain(|id| want.contains(id));
        let mut failed = Vec::new();
        for id in want {
            if self.media.contains(&id) || self.in_flight.contains(&id) {
                continue;
            }
            match self.paths.get(&id) {
                Some(path) if self.to_loader.send((id, path.clone())).is_ok() => {
                    self.in_flight.insert(id);
                }
                Some(path) => {
                    // The loader is gone (it never panics on a bad file): decode here.
                    match TrackBuffer::load(&SymphoniaDecoder, path, self.sample_rate_hz) {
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
        while let Ok((id, loaded)) = self.from_loader.try_recv() {
            self.in_flight.remove(&id);
            match loaded {
                Ok(track) => self.media.insert(id, track),
                Err(why) => failed.push((id, why)),
            }
        }
        failed
    }

    /// Whether every track in `ids` is loaded.
    pub(crate) fn has_all(&self, ids: impl IntoIterator<Item = TrackId>) -> bool {
        ids.into_iter().all(|id| self.media.contains(&id))
    }

    /// Loads what `wanted` lists and is missing, waiting for it; drops what it does not list.
    /// Returns the tracks that could not be loaded (file gone or unreadable), with why; the
    /// caller stops planning them. Never fails as a whole: one bad file must not end a set.
    /// For start-up and offline use; the live loop uses `request` and `poll`.
    pub(crate) fn ensure(&mut self, wanted: &[TrackId]) -> Vec<(TrackId, String)> {
        let mut failed = self.request(wanted);
        while !self.in_flight.is_empty() {
            match self.from_loader.recv() {
                Ok((id, loaded)) => {
                    self.in_flight.remove(&id);
                    match loaded {
                        Ok(track) => self.media.insert(id, track),
                        Err(why) => failed.push((id, why)),
                    }
                }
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
}

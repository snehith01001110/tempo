//! Separation in the background (ST-04, ADR 0043).
//!
//! One job, under the live process's scheduler (PF-07, [`crate::jobs`]), works through the
//! folder's tracks: the current plan first, then the shortlist, then the rest in path order.
//! For each it decodes the file, has the separator write the stems into the stem store (ST-03),
//! then loads them back (the four sum to the file by construction), measures the stems layer
//! (each stem's level per beat) and the stem waveforms, and tells the live set. The set takes
//! that as a logged input ([`dj_server::CommandKind::StemsReady`]) and the planner uses the
//! stems from its next replan. A set never waits for any of this.
//!
//! The job waits its turn between the separator's segments (7.8 s of audio for htdemucs), so a
//! job with more right of way, an underrun or memory pressure holds it within a few seconds; a
//! track stopped halfway leaves no entry (the store writes `entry.json` last) and is separated
//! again from its start, so a crash loses that track's progress only.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use dj_analysis::decode::file_decoder;
use dj_analysis::stem_layer::stem_layer;
use dj_core::config::Config;
use dj_core::decode::{DecodedAudio, Decoder};
use dj_core::ids::TrackId;
use dj_core::stems::{SeparatorGrade, Stem, StemAudio, StemStore, beats_digest};
use dj_core::visuals::{LaneKind, Waveform, peak_byte};
use dj_library::FsStemStore;

use crate::jobs::{JobKind, Scheduler, Ticket};

/// How often an idle job looks for new work.
const IDLE_POLL: Duration = Duration::from_millis(500);

/// Id of the `folder` separator (stems another program made).
pub(crate) const FOLDER_SEPARATOR: &str = "folder:1";

/// A track the job may separate.
#[derive(Clone, Debug)]
pub(crate) struct StemTrack {
    /// Identity.
    pub(crate) id: TrackId,
    /// Its file.
    pub(crate) path: PathBuf,
    /// Its beat times, seconds (empty without a grid).
    pub(crate) beats: Vec<f64>,
}

/// Where the stem store lives: beside the library database.
pub(crate) fn store_for(db: &Path) -> FsStemStore {
    FsStemStore::new(db.parent().unwrap_or(Path::new(".")).join("stems"))
}

/// The key the stem waveforms of `separator` are stored under, beside the mix's `key`.
pub(crate) fn waveform_key(key: &str, separator: &str) -> String {
    format!("{key}:stems:{separator}")
}

/// The separator this build and configuration run, by id, or why there is none.
pub(crate) fn separator_id(config: &Config, models: &Path) -> Result<String, String> {
    let cfg = &config.analysis.stems;
    match cfg.separator.as_str() {
        "none" => Err("stems are off (analysis.stems.separator = none)".to_owned()),
        "folder" => Ok(FOLDER_SEPARATOR.to_owned()),
        // The seat for a licensed on-device splitter (ST-06): a vendor's library would go
        // behind `StemSeparator` here, with an id `licensed:<vendor>:<sdk version>:<model
        // hash>` and the declaration `playback`, may ship. None is signed for; what one must
        // offer is in docs/release/stem-vendors.md.
        "licensed" => {
            Err("no licensed separator in this build (docs/release/stem-vendors.md)".to_owned())
        }
        _ => htdemucs_id(config, models),
    }
}

#[cfg(feature = "research-models")]
fn htdemucs_id(config: &Config, models: &Path) -> Result<String, String> {
    use dj_analysis::htdemucs::{MODEL_NAME, SEPARATOR_VERSION};
    if !config.analysis.stems.allow_research_models {
        return Err(
            "htdemucs is research-only: allow it with analysis.stems.allow_research_models"
                .to_owned(),
        );
    }
    let store = dj_analysis::models::ModelStore::with_research_models(models, true);
    let entry = store
        .entry(MODEL_NAME)
        .ok_or_else(|| "htdemucs is not in the research manifest".to_owned())?;
    if !models.join(&entry.file).is_file() {
        return Err(
            "htdemucs weights are not fetched (scripts/fetch-models --set research)".into(),
        );
    }
    let hash: String = entry.sha256.chars().take(8).collect();
    Ok(format!("{MODEL_NAME}:{hash}:{SEPARATOR_VERSION}"))
}

#[cfg(not(feature = "research-models"))]
fn htdemucs_id(_config: &Config, _models: &Path) -> Result<String, String> {
    Err("no separator in this build (htdemucs is in the personal build only)".to_owned())
}

/// What makes stems.
enum Splitter {
    /// Stems another program made, read from `<dir>/<file stem>/<stem>.wav`.
    Folder(PathBuf),
    /// The research-only `htdemucs` (personal build), loaded at its first track and dropped
    /// when the job runs out of work.
    #[cfg(feature = "research-models")]
    HtDemucs {
        models: PathBuf,
        threads: usize,
        loaded: Option<Box<dj_analysis::htdemucs::HtDemucs>>,
    },
}

impl Splitter {
    fn new(config: &Config, models: &Path) -> Self {
        let cfg = &config.analysis.stems;
        match cfg.separator.as_str() {
            #[cfg(feature = "research-models")]
            "htdemucs" => Splitter::HtDemucs {
                models: models.to_owned(),
                threads: cfg.threads as usize,
                loaded: None,
            },
            _ => {
                let _ = models;
                Splitter::Folder(PathBuf::from(cfg.folder.clone().unwrap_or_default()))
            }
        }
    }

    /// Drops what it holds between tracks (the model).
    fn unload(&mut self) {
        #[cfg(feature = "research-models")]
        if let Splitter::HtDemucs { loaded, .. } = self {
            *loaded = None;
        }
    }

    /// Writes `track`'s stems into `store`. `between` is called between pieces of work and
    /// returns false to stop; then `Ok(false)` and nothing is stored.
    fn split(
        &mut self,
        track: &StemTrack,
        audio: &DecodedAudio,
        store: &FsStemStore,
        separator: &str,
        between: &mut dyn FnMut() -> bool,
    ) -> anyhow::Result<bool> {
        match self {
            Splitter::Folder(dir) => {
                let stems = folder_stems(dir, &track.path, audio)?;
                if !between() {
                    return Ok(false);
                }
                store.save(track.id, separator, &stems)?;
                Ok(true)
            }
            #[cfg(feature = "research-models")]
            Splitter::HtDemucs {
                models,
                threads,
                loaded,
            } => {
                use dj_analysis::StemSeparator;
                let sep = match loaded {
                    Some(s) => s,
                    None => {
                        let store = dj_analysis::models::ModelStore::with_research_models(
                            models.as_path(),
                            true,
                        );
                        loaded.insert(Box::new(dj_analysis::htdemucs::HtDemucs::load(
                            &store, *threads,
                        )?))
                    }
                };
                anyhow::ensure!(
                    sep.id() == separator,
                    "htdemucs loaded as {}, expected {separator}",
                    sep.id()
                );
                htdemucs_into_store(sep, track.id, audio, store, between)
            }
        }
    }
}

/// Separates `audio` with htdemucs into `store`. At the model's rate the stems go into the
/// store as they are made (memory does not grow with the track); at other rates they are
/// collected and resampled first (ST-02). `between` runs after every segment; false stops.
#[cfg(feature = "research-models")]
pub(crate) fn htdemucs_into_store(
    sep: &mut dj_analysis::htdemucs::HtDemucs,
    track: TrackId,
    audio: &DecodedAudio,
    store: &FsStemStore,
    between: &mut dyn FnMut() -> bool,
) -> anyhow::Result<bool> {
    use dj_analysis::htdemucs::SAMPLE_RATE_HZ;
    use dj_analysis::{AnalysisError, StemSeparator};
    use dj_library::stems::STORED_STEMS;
    let id = sep.id();
    let stopped = std::cell::Cell::new(false);
    let mut progress = |_: usize, _: usize| {
        if !stopped.get() && !between() {
            stopped.set(true);
        }
    };
    if audio.sample_rate_hz == SAMPLE_RATE_HZ {
        let n = audio.channels.len();
        let mut writer = store.writer(track, &id, audio.sample_rate_hz, n)?;
        let mut silence = Vec::new();
        let result = sep.separate_into(
            audio,
            &STORED_STEMS,
            &mut |pieces| {
                if stopped.get() {
                    return Err(AnalysisError::Failed("stopped".to_owned()));
                }
                for (stem, [l, r]) in pieces {
                    silence.resize(l.len(), 0.0);
                    let channels: Vec<&[f32]> = (0..n)
                        .map(|c| match c {
                            0 => *l,
                            1 => *r,
                            _ => silence.as_slice(),
                        })
                        .collect();
                    writer
                        .push(*stem, &channels)
                        .map_err(|e| AnalysisError::Failed(e.to_string()))?;
                }
                Ok(())
            },
            &mut progress,
        );
        if stopped.get() {
            return Ok(false);
        }
        result?;
        writer.finish()?;
    } else {
        let stems = sep.separate_stems(audio, &STORED_STEMS, &mut progress)?;
        if stopped.get() {
            return Ok(false);
        }
        store.save(track, &id, &stems)?;
    }
    Ok(true)
}

/// The stems another program made for `file`: `<dir>/<file stem>/{vocals,drums,bass}.wav`, at
/// the file's rate; a stem a few frames longer or shorter than the file is cut or padded.
fn folder_stems(dir: &Path, file: &Path, audio: &DecodedAudio) -> anyhow::Result<StemAudio> {
    let name = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let frames = audio.frames();
    let mut stems = Vec::new();
    for stem in dj_library::stems::STORED_STEMS {
        let path = dir.join(&name).join(format!("{}.wav", stem.name()));
        let decoded = file_decoder()
            .decode(&path)
            .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
        anyhow::ensure!(
            decoded.sample_rate_hz == audio.sample_rate_hz,
            "{}: {} Hz, the file is {} Hz",
            path.display(),
            decoded.sample_rate_hz,
            audio.sample_rate_hz
        );
        let mut channels = decoded.channels;
        let n = audio.channels.len();
        while channels.len() < n {
            let copy = channels.first().cloned().unwrap_or_default();
            channels.push(copy);
        }
        channels.truncate(n);
        for c in &mut channels {
            c.resize(frames, 0.0);
        }
        stems.push((stem, channels));
    }
    Ok(StemAudio {
        sample_rate_hz: audio.sample_rate_hz,
        stems,
    })
}

/// The four stem lanes of a waveform with the mix waveform's points: `frames_per_point` frames
/// at `engine_rate` each, the peak of each stem's mid signal (as the mix lanes take it).
pub(crate) fn stem_waveform(
    stems: &StemAudio,
    engine_rate: u32,
    frames_per_point: u32,
) -> Waveform {
    let rate = f64::from(stems.sample_rate_hz.max(1));
    let frames = stems
        .stems
        .first()
        .and_then(|(_, c)| c.first())
        .map_or(0, Vec::len);
    let step = f64::from(frames_per_point.max(1));
    let scale = f64::from(engine_rate) / rate;
    let n = ((frames as f64 * scale).round() / step).ceil() as usize;
    let lanes = [
        (Stem::Drums, LaneKind::Drums),
        (Stem::Bass, LaneKind::Bass),
        (Stem::Vocals, LaneKind::Vocals),
        (Stem::Other, LaneKind::Other),
    ]
    .iter()
    .map(|&(stem, kind)| {
        let mut peaks = vec![0.0f32; n];
        if let Some(ch) = stems.get(stem) {
            let left = ch.first().map_or(&[][..], Vec::as_slice);
            let right = ch.get(1).map_or(left, Vec::as_slice);
            for (i, (l, r)) in left.iter().zip(right).enumerate() {
                let p = ((i as f64 * scale / step) as usize).min(n.saturating_sub(1));
                if let Some(slot) = peaks.get_mut(p) {
                    *slot = slot.max((0.5 * (l + r)).abs());
                }
            }
        }
        (kind, peaks.into_iter().map(peak_byte).collect())
    })
    .collect();
    Waveform {
        sample_rate_hz: engine_rate,
        frames_per_point,
        lanes,
    }
}

/// The level of the residual between the four stems summed and the file, in dB against the
/// file (the worst channel); -inf when they sum exactly.
pub(crate) fn residual_db(stems: &StemAudio, mix: &[Vec<f32>]) -> f64 {
    let mut worst = f64::NEG_INFINITY;
    for (c, m) in mix.iter().enumerate() {
        let (mut err, mut sig) = (0.0f64, 0.0f64);
        for (i, &x) in m.iter().enumerate() {
            let sum: f32 = stems
                .stems
                .iter()
                .filter_map(|(_, ch)| ch.get(c).and_then(|v| v.get(i)))
                .sum();
            err += f64::from(sum - x).powi(2);
            sig += f64::from(x).powi(2);
        }
        if sig > 0.0 && err > 0.0 {
            worst = worst.max(10.0 * (err / sig).log10());
        }
    }
    worst
}

/// Where the job stands, shared with the live set.
#[derive(Debug, Default)]
struct Shared {
    /// Every track of the folder, in path order.
    tracks: Vec<StemTrack>,
    /// Tracks to do first: the plan, then the shortlist.
    priority: Vec<TrackId>,
    /// Tracks of the current plan: their stems are never evicted.
    keep: HashSet<TrackId>,
    /// Tracks whose stems, layer and waveforms are stored.
    ready: HashSet<TrackId>,
    /// Ready at the start, to check their layer and waveforms once.
    unchecked: HashSet<TrackId>,
    /// Tracks the live set was told have stems (ready at its start, or announced since).
    announced: HashSet<TrackId>,
    /// Tracks that could not be separated (not tried again this run).
    failed: HashSet<TrackId>,
    /// The track being separated.
    current: Option<TrackId>,
    /// Bytes in the stem store.
    cache_bytes: u64,
    /// The store reached its cap: only the plan and the shortlist are separated.
    full: bool,
}

/// What the status says about stems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StemsStatus {
    /// The separator's id, or why there is none.
    pub(crate) separator: Result<String, String>,
    /// Tracks of the folder with stems.
    pub(crate) ready: u32,
    /// Tracks of the folder.
    pub(crate) total: u32,
    /// The track being separated.
    pub(crate) separating: Option<TrackId>,
    /// Bytes in the stem store.
    pub(crate) cache_bytes: u64,
    /// The store is at its cap: only the plan and the shortlist are separated.
    pub(crate) full: bool,
}

/// What a finished track changed, for the live set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Its stems are ready.
    Ready(TrackId),
    /// Its stems were evicted to keep the store under its cap.
    Gone(TrackId),
}

/// The background separation job of one folder.
pub(crate) struct Separation {
    separator: Result<String, String>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    changes: mpsc::Receiver<Change>,
    /// Announces tracks that join with their stems already stored (PF-03).
    announce: mpsc::Sender<Change>,
    thread: Option<JoinHandle<()>>,
    store: FsStemStore,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Separation {
    /// The tracks of `tracks` whose stems by the configured separator are ready now (stored,
    /// with their layer), without starting anything.
    pub(crate) fn ready_now(
        config: &Config,
        models: &Path,
        db: &Path,
        tracks: &[TrackId],
    ) -> HashSet<TrackId> {
        let Ok(separator) = separator_id(config, models) else {
            return HashSet::new();
        };
        let store = store_for(db);
        let with_layer = dj_library::Library::open(db)
            .and_then(|lib| lib.stem_layer_tracks(&separator))
            .unwrap_or_default();
        tracks
            .iter()
            .copied()
            .filter(|id| with_layer.contains(id) && store.contains(*id, &separator))
            .collect()
    }

    /// Fills each track's activity into its analysis when a set starts (AN-03): from the
    /// stems layer for tracks in `ready` whose layer was measured on the analysis's grid,
    /// else from Apple's analysis where it is stored (ST-06, `analysis.stems.system_activity`),
    /// else from our own split (which knows no vocals, so vocal fields stay unknown). With
    /// the vocals known, the hook and section labels are made again (AN-04). Returns
    /// the vocal lines (start, end in seconds) of the tracks whose source knows the vocals,
    /// with that source.
    pub(crate) fn fill_activity(
        config: &Config,
        models: &Path,
        db: &Path,
        plan: &mut [dj_planner::PlanTrack],
        ready: &HashSet<TrackId>,
    ) -> std::collections::HashMap<TrackId, (Vec<(f64, f64)>, dj_server::VocalSource)> {
        use dj_analysis::activity::{apply, from_frames, from_mix_map, from_stem_layer};
        use dj_core::stems::SYSTEM_ACTIVITY_SOURCE;
        let cfg = &config.analysis.stems.activity;
        let separator = separator_id(config, models).ok();
        let library = dj_library::Library::open(db).ok();
        let mut lines = std::collections::HashMap::new();
        for t in plan.iter_mut() {
            let Some(analysis) = t.analysis.as_mut() else {
                continue;
            };
            let Some(grid) = &analysis.grid else {
                continue;
            };
            let beats: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
            let layer = match (&separator, &library) {
                (Some(sep), Some(lib)) if ready.contains(&t.id) => lib
                    .stem_layer(t.id, sep)
                    .ok()
                    .flatten()
                    .filter(|l| l.beats == beats_digest(&beats)),
                _ => None,
            };
            // Without stems, Apple's analysis where it was stored (ST-06), else our own split.
            let system = match (&layer, &library) {
                (None, Some(lib)) if config.analysis.stems.system_activity => lib
                    .system_activity(t.id, SYSTEM_ACTIVITY_SOURCE)
                    .ok()
                    .flatten(),
                _ => None,
            };
            let activity = match (&layer, &system) {
                (Some(l), _) => from_stem_layer(l, SeparatorGrade::Playback, &beats, cfg),
                (None, Some(f)) => from_frames(f, &beats, cfg),
                (None, None) => match &analysis.mix_map {
                    Some(m) => from_mix_map(m, cfg),
                    None => continue,
                },
            };
            if let Some(found) = &activity.vocal_lines {
                // Only the stems and the system's analysis know the vocals (our own split
                // does not).
                let source = if layer.is_some() {
                    dj_server::VocalSource::Stems
                } else {
                    dj_server::VocalSource::System
                };
                let spans = found.iter().map(|l| (l.start_s, l.end_s)).collect();
                lines.insert(t.id, (spans, source));
            }
            let vocals_known = activity.vocal_lines.is_some();
            let analysis = Arc::make_mut(analysis);
            apply(analysis, &activity, cfg);
            if vocals_known {
                // The vocals are known now: the hook and the section labels are chosen again
                // with them (AN-04).
                dj_analysis::events::describe(analysis, &config.analysis.events);
            }
        }
        lines
    }

    /// Starts the job for `tracks` (path order); `ready` are those with stems already. With no
    /// separator the job does nothing and the status says why.
    pub(crate) fn start(
        config: &Config,
        models: &Path,
        db: &Path,
        tracks: Vec<StemTrack>,
        ready: HashSet<TrackId>,
        jobs: Scheduler,
    ) -> Self {
        let separator = separator_id(config, models);
        let store = store_for(db);
        let shared = Arc::new(Mutex::new(Shared {
            tracks,
            unchecked: ready.clone(),
            announced: ready.clone(),
            ready,
            cache_bytes: store.size_bytes().unwrap_or(0),
            ..Shared::default()
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, changes) = mpsc::channel();
        let announce = tx.clone();
        let thread = separator.as_ref().ok().and_then(|id| {
            let job = Job {
                splitter: Splitter::new(config, models),
                separator: id.clone(),
                shared: Arc::clone(&shared),
                stop: Arc::clone(&stop),
                changes: tx,
                jobs,
                store: store.clone(),
                db: db.to_owned(),
                cap_bytes: config.library.stems.cap_bytes(),
                engine_rate: config.engine.sample_rate_hz,
                frames_per_point: config.visuals.frames_per_point,
                waveform_key: dj_engine::waveform::waveform_key(
                    &config.engine,
                    config.visuals.frames_per_point,
                ),
            };
            std::thread::Builder::new()
                .name("dj-stems".into())
                .spawn(move || job.run())
                .map_err(|e| tracing::warn!("could not start separating stems: {e}"))
                .ok()
        });
        Self {
            separator,
            shared,
            stop,
            changes,
            announce,
            thread,
            store,
        }
    }

    /// Tracks joined the set while it plays (PF-03): they are separated like the rest, in path
    /// order; `ready` (their stems already stored) are announced at once and checked once.
    pub(crate) fn add_tracks(&self, more: Vec<StemTrack>, ready: &HashSet<TrackId>) {
        let mut s = lock(&self.shared);
        for t in more {
            if s.tracks.iter().any(|k| k.id == t.id) {
                continue;
            }
            if ready.contains(&t.id) {
                s.ready.insert(t.id);
                s.unchecked.insert(t.id);
                if s.announced.insert(t.id) {
                    let _ = self.announce.send(Change::Ready(t.id));
                }
            }
            s.tracks.push(t);
        }
        s.tracks.sort_by(|a, b| a.path.cmp(&b.path));
    }

    /// The separator's id, if there is one.
    pub(crate) fn separator(&self) -> Option<&str> {
        self.separator.as_deref().ok()
    }

    /// The stem store.
    pub(crate) fn store(&self) -> &FsStemStore {
        &self.store
    }

    /// What to do first (the plan, then the shortlist) and what never to evict (the plan).
    pub(crate) fn set_priority(&self, plan: &[TrackId], shortlist: &[TrackId]) {
        let mut s = lock(&self.shared);
        s.priority = plan.iter().chain(shortlist).copied().collect();
        s.keep = plan.iter().copied().collect();
    }

    /// Tracks that changed since the last call.
    pub(crate) fn changes(&self) -> Vec<Change> {
        self.changes.try_iter().collect()
    }

    /// Where it stands.
    pub(crate) fn status(&self) -> StemsStatus {
        let s = lock(&self.shared);
        StemsStatus {
            separator: self.separator.clone(),
            ready: s.ready.len() as u32,
            total: s.tracks.len() as u32,
            separating: s.current,
            cache_bytes: s.cache_bytes,
            full: s.full,
        }
    }

    /// Stops the job at its next segment and waits for it.
    pub(crate) fn stop(mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Separation {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The job's own side.
struct Job {
    splitter: Splitter,
    separator: String,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    changes: mpsc::Sender<Change>,
    jobs: Scheduler,
    store: FsStemStore,
    db: PathBuf,
    cap_bytes: u64,
    engine_rate: u32,
    frames_per_point: u32,
    waveform_key: String,
}

/// What to do with a track.
enum Work {
    /// Separate it (or, if its stems are stored, measure them).
    Make(StemTrack),
    /// Its stems were ready at the start: check its layer and waveforms.
    Check(StemTrack),
}

impl Job {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// The next thing to do: unchecked tracks first (cheap), then the priority list, then the
    /// rest in path order unless the store is full.
    fn next(&self) -> Option<Work> {
        let s = lock(&self.shared);
        let find = |id: TrackId| s.tracks.iter().find(|t| t.id == id).cloned();
        if let Some(t) = s.tracks.iter().find(|t| s.unchecked.contains(&t.id)) {
            return Some(Work::Check(t.clone()));
        }
        let todo = |id: &TrackId| !s.ready.contains(id) && !s.failed.contains(id);
        if let Some(t) = s
            .priority
            .iter()
            .find(|id| todo(id))
            .and_then(|id| find(*id))
        {
            return Some(Work::Make(t));
        }
        if s.full {
            return None;
        }
        s.tracks
            .iter()
            .find(|t| todo(&t.id))
            .cloned()
            .map(Work::Make)
    }

    fn run(mut self) {
        let mut lib: Option<dj_library::Library> = None;
        let mut ticket: Option<Ticket> = None;
        while !self.stopped() {
            let Some(work) = self.next() else {
                // Out of work: leave the scheduler and free the model.
                ticket = None;
                self.splitter.unload();
                std::thread::sleep(IDLE_POLL);
                continue;
            };
            if lib.is_none() {
                lib = dj_library::Library::open(&self.db)
                    .map_err(|e| tracing::warn!("stems: {e}"))
                    .ok();
            }
            let Some(l) = lib.as_mut() else {
                std::thread::sleep(IDLE_POLL);
                continue;
            };
            match work {
                Work::Check(t) => {
                    let current = l
                        .stem_layer(t.id, &self.separator)
                        .ok()
                        .flatten()
                        .is_some_and(|layer| layer.beats == beats_digest(&t.beats))
                        && l.waveform(t.id, &waveform_key(&self.waveform_key, &self.separator))
                            .ok()
                            .flatten()
                            .is_some();
                    let mut s = lock(&self.shared);
                    s.unchecked.remove(&t.id);
                    if !current {
                        // Measured again from the stored stems; it stays ready meanwhile.
                        s.ready.remove(&t.id);
                        s.priority.insert(0, t.id);
                    }
                }
                Work::Make(t) => {
                    let ticket =
                        ticket.get_or_insert_with(|| self.jobs.register(JobKind::Separation));
                    if !ticket.checkpoint_unless(&self.stop) {
                        break;
                    }
                    lock(&self.shared).current = Some(t.id);
                    let done = self.make(&t, l, ticket);
                    let mut s = lock(&self.shared);
                    s.current = None;
                    match done {
                        Ok(true) => {
                            s.ready.insert(t.id);
                            if s.announced.insert(t.id) {
                                let _ = self.changes.send(Change::Ready(t.id));
                            }
                            drop(s);
                            self.enforce_cap();
                        }
                        Ok(false) => break,
                        Err(e) => {
                            tracing::warn!("separating {}: {e:#}", t.path.display());
                            s.failed.insert(t.id);
                        }
                    }
                }
            }
        }
    }

    /// Separates `t` unless its stems are stored, then measures them. `Ok(false)` when stopped.
    fn make(
        &mut self,
        t: &StemTrack,
        lib: &mut dj_library::Library,
        ticket: &Ticket,
    ) -> anyhow::Result<bool> {
        let audio = file_decoder()
            .decode(&t.path)
            .map_err(|e| anyhow::anyhow!("{}: {e}", t.path.display()))?;
        if !self.store.contains(t.id, &self.separator) {
            let stop = Arc::clone(&self.stop);
            let mut between = || ticket.checkpoint_unless(&stop);
            if !self
                .splitter
                .split(t, &audio, &self.store, &self.separator, &mut between)?
            {
                return Ok(false);
            }
        }
        let stems = self
            .store
            .load(t.id, &self.separator, audio.sample_rate_hz, &audio.channels)?
            .ok_or_else(|| anyhow::anyhow!("the stems were not stored"))?;
        let residual = residual_db(&stems, &audio.channels);
        tracing::debug!("stems of {}: residual {residual:.1} dB", t.path.display());
        let layer = stem_layer(&stems, &self.separator, &t.beats)?;
        lib.store_stem_layer(t.id, &layer)?;
        let w = stem_waveform(&stems, self.engine_rate, self.frames_per_point);
        lib.store_waveform(
            t.id,
            &waveform_key(&self.waveform_key, &self.separator),
            &w.to_bytes(),
        )?;
        Ok(true)
    }

    /// Keeps the store under its cap; tracks of this folder whose stems went are reported.
    fn enforce_cap(&self) {
        let keep = lock(&self.shared).keep.clone();
        match self.store.enforce_cap(self.cap_bytes, &keep) {
            Ok(ev) => {
                let mut s = lock(&self.shared);
                s.cache_bytes = ev.bytes_after;
                s.full = ev.bytes_after >= self.cap_bytes;
                for e in ev.removed {
                    s.ready.remove(&e.track);
                    if s.announced.remove(&e.track) {
                        let _ = self.changes.send(Change::Gone(e.track));
                    }
                }
            }
            Err(e) => tracing::warn!("keeping the stem store under its cap: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn stem_waveforms_have_the_mix_waveform_points_at_the_engine_rate() {
        // One second at 44.1 kHz, shown at 48 kHz with 256 frames a point: 188 points.
        let n = 44_100;
        let ones = vec![0.5f32; n];
        let zeros = vec![0.0f32; n];
        let stems = StemAudio {
            sample_rate_hz: 44_100,
            stems: vec![
                (Stem::Vocals, vec![ones.clone(), ones.clone()]),
                (Stem::Drums, vec![zeros.clone(), zeros.clone()]),
            ],
        };
        let w = stem_waveform(&stems, 48_000, 256);
        assert_eq!(w.points(), 48_000usize.div_ceil(256));
        let lanes: Vec<LaneKind> = w.lanes.iter().map(|l| l.0).collect();
        assert_eq!(
            lanes,
            vec![
                LaneKind::Drums,
                LaneKind::Bass,
                LaneKind::Vocals,
                LaneKind::Other
            ]
        );
        assert!(w.lanes[2].1.iter().all(|&b| b == peak_byte(0.5)));
        assert!(w.lanes[0].1.iter().all(|&b| b == 0));
        assert!(w.lanes[3].1.iter().all(|&b| b == 0));
    }

    #[test]
    fn the_residual_of_stems_that_sum_to_the_mix_is_minus_infinity() {
        let mix = vec![vec![0.5f32, -0.25, 0.125]];
        let stems = StemAudio {
            sample_rate_hz: 8_000,
            stems: vec![
                (Stem::Vocals, vec![vec![0.25, -0.25, 0.0]]),
                (Stem::Other, vec![vec![0.25, 0.0, 0.125]]),
            ],
        };
        assert_eq!(residual_db(&stems, &mix), f64::NEG_INFINITY);
        let off = StemAudio {
            sample_rate_hz: 8_000,
            stems: vec![(Stem::Other, vec![vec![0.5, -0.25, 0.0]])],
        };
        assert!(residual_db(&off, &mix) > -30.0);
    }
}

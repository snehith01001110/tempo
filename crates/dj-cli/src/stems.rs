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
use dj_core::config::Config;
use dj_core::decode::Decoder;
use dj_core::ids::TrackId;
#[cfg(test)]
use dj_core::stems::StemAudio;
use dj_core::stems::{SeparatorGrade, Stem, beats_digest};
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
    /// Its beat times.
    pub(crate) beats: Beats,
}

/// A track's beat times, as the separation job reads them.
#[derive(Clone, Debug)]
pub(crate) enum Beats {
    /// Known, seconds (empty without a grid).
    Times(Vec<f64>),
    /// Read from the track's analysis when the job comes to it (PF-06: a live set keeps no
    /// analysis in memory, and a job's list holds every track of the library).
    Of(dj_planner::PlanTrack),
}

impl Beats {
    /// The beats of `t`'s analysis: now if it is held, else read when needed.
    pub(crate) fn of(t: &dj_planner::PlanTrack) -> Self {
        let read = Self::Of(t.clone());
        if t.is_stored() {
            read
        } else {
            Self::Times(read.times())
        }
    }

    /// The beat times, seconds (empty without a grid).
    pub(crate) fn times(&self) -> Vec<f64> {
        match self {
            Self::Times(t) => t.clone(),
            Self::Of(t) => t
                .analysis()
                .and_then(|a| {
                    a.grid
                        .as_ref()
                        .map(|g| g.beats.iter().map(|b| b.time_s).collect())
                })
                .unwrap_or_default(),
        }
    }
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
        store: &FsStemStore,
        separator: &str,
        between: &mut dyn FnMut() -> bool,
    ) -> anyhow::Result<bool> {
        match self {
            Splitter::Folder(dir) => folder_into_store(dir, track, store, separator, between),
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
                // The network reads its segments from the whole file (ST-02); it is dropped as
                // soon as the stems are stored.
                let audio = file_decoder()
                    .decode(&track.path)
                    .map_err(|e| anyhow::anyhow!("{}: {e}", track.path.display()))?;
                htdemucs_into_store(sep, track.id, &audio, store, between)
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
    audio: &dj_core::decode::DecodedAudio,
    store: &FsStemStore,
    between: &mut dyn FnMut() -> bool,
) -> anyhow::Result<bool> {
    use dj_analysis::htdemucs::SAMPLE_RATE_HZ;
    use dj_analysis::{AnalysisError, StemSeparator};
    use dj_core::stems::StemStore;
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

/// Frames of silence handed to the store at a time where a stem is shorter than its file.
const PAD_PIECE: usize = 4_096;

/// Stores the stems another program made for `track`'s file:
/// `<dir>/<file stem>/{vocals,drums,bass}.wav`, at the file's rate, mapped to its channels (a
/// mono stem is copied to every channel); a stem a few frames longer or shorter than the file is
/// cut or padded. Streamed: each stem is read twice in pieces, once for its peak (the scale
/// `StemStore::save` would choose, so the files are those `save` writes, byte for byte) and
/// once into the store; nothing that grows with the track is held.
fn folder_into_store(
    dir: &Path,
    track: &StemTrack,
    store: &FsStemStore,
    separator: &str,
    between: &mut dyn FnMut() -> bool,
) -> anyhow::Result<bool> {
    let name = track
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // The file's shape, decoded in pieces and nothing kept.
    let info = file_decoder()
        .decode_pieces(&track.path, &mut |_, _| Ok(()))
        .map_err(|e| anyhow::anyhow!("{}: {e}", track.path.display()))?;
    let (rate, n, frames) = (info.sample_rate_hz, info.channels, info.frames);
    anyhow::ensure!(n > 0, "{}: no channels", track.path.display());
    let paths: Vec<(Stem, PathBuf)> = dj_library::stems::STORED_STEMS
        .iter()
        .map(|&s| (s, dir.join(&name).join(format!("{}.wav", s.name()))))
        .collect();
    let mut scales = Vec::with_capacity(paths.len());
    for (stem, path) in &paths {
        let mut peak = 0.0f32;
        folder_stem_pieces(path, rate, n, frames, &mut |piece| {
            for v in piece.iter().copied().flatten() {
                if v.is_finite() {
                    peak = peak.max(v.abs());
                }
            }
            Ok(())
        })?;
        scales.push((*stem, peak.max(1.0)));
        if !between() {
            return Ok(false);
        }
    }
    let mut writer = store.writer_with_scales(track.id, separator, rate, n, &scales)?;
    for (stem, path) in &paths {
        folder_stem_pieces(path, rate, n, frames, &mut |piece| {
            writer.push(*stem, piece).map_err(anyhow::Error::from)
        })?;
        if !between() {
            return Ok(false);
        }
    }
    writer.finish()?;
    Ok(true)
}

/// Decodes one folder stem in pieces, as `n` channels and exactly `frames` frames at `rate`
/// (cut, or padded with silence), handing each piece to `sink`.
fn folder_stem_pieces(
    path: &Path,
    rate: u32,
    n: usize,
    frames: usize,
    sink: &mut dyn FnMut(&[&[f32]]) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut at = 0usize;
    let mut failed: Option<anyhow::Error> = None;
    let decoded = file_decoder().decode_pieces(path, &mut |r, piece| {
        if r != rate {
            failed = Some(anyhow::anyhow!(
                "{}: {r} Hz, the file is {rate} Hz",
                path.display()
            ));
            return Err(dj_core::decode::DecodeError::Unsupported("rate".into()));
        }
        let len = piece.first().map_or(0, |c| c.len());
        let take = len.min(frames - at);
        if take == 0 {
            return Ok(());
        }
        let silence;
        let channels: Vec<&[f32]> = if piece.is_empty() {
            silence = vec![0.0f32; take];
            vec![silence.as_slice(); n]
        } else {
            (0..n)
                .map(|c| &piece.get(c).unwrap_or(&piece[0])[..take])
                .collect()
        };
        if let Err(e) = sink(&channels) {
            failed = Some(e);
            return Err(dj_core::decode::DecodeError::Corrupt("stopped".into()));
        }
        at += take;
        Ok(())
    });
    if let Some(e) = failed {
        return Err(e);
    }
    decoded.map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let silence = vec![0.0f32; PAD_PIECE];
    while at < frames {
        let k = PAD_PIECE.min(frames - at);
        sink(&vec![&silence[..k]; n])?;
        at += k;
    }
    Ok(())
}

/// The four stem lanes of a waveform with the mix waveform's points, built piece by piece:
/// `frames_per_point` frames at `engine_rate` each, the peak of each stem's mid signal (as the
/// mix lanes take it).
pub(crate) struct StemWaveform {
    engine_rate: u32,
    frames_per_point: u32,
    /// Engine frames per stored frame.
    scale: f64,
    step: f64,
    /// Frames pushed so far.
    at: usize,
    /// Peaks per lane, in the order of [`StemWaveform::LANES`].
    peaks: Vec<Vec<f32>>,
}

impl StemWaveform {
    /// The lanes, in the order they are drawn.
    const LANES: [(Stem, LaneKind); 4] = [
        (Stem::Drums, LaneKind::Drums),
        (Stem::Bass, LaneKind::Bass),
        (Stem::Vocals, LaneKind::Vocals),
        (Stem::Other, LaneKind::Other),
    ];

    /// For stems `frames` long at `rate`.
    pub(crate) fn new(frames: usize, rate: u32, engine_rate: u32, frames_per_point: u32) -> Self {
        let step = f64::from(frames_per_point.max(1));
        let scale = f64::from(engine_rate) / f64::from(rate.max(1));
        let n = ((frames as f64 * scale).round() / step).ceil() as usize;
        Self {
            engine_rate,
            frames_per_point,
            scale,
            step,
            at: 0,
            peaks: vec![vec![0.0f32; n]; Self::LANES.len()],
        }
    }

    /// Takes the stems' next piece (each stem's channels, all the same length).
    pub(crate) fn push(&mut self, stems: &[(Stem, Vec<Vec<f32>>)]) {
        let n = self.peaks.first().map_or(0, Vec::len);
        let mut len = 0;
        for ((stem, _), peaks) in Self::LANES.iter().zip(self.peaks.iter_mut()) {
            let Some((_, ch)) = stems.iter().find(|(s, _)| s == stem) else {
                continue;
            };
            let left = ch.first().map_or(&[][..], Vec::as_slice);
            let right = ch.get(1).map_or(left, Vec::as_slice);
            len = len.max(left.len());
            for (j, (l, r)) in left.iter().zip(right).enumerate() {
                let i = self.at + j;
                let p = ((i as f64 * self.scale / self.step) as usize).min(n.saturating_sub(1));
                if let Some(slot) = peaks.get_mut(p) {
                    *slot = slot.max((0.5 * (l + r)).abs());
                }
            }
        }
        self.at += len;
    }

    /// The waveform.
    pub(crate) fn finish(self) -> Waveform {
        Waveform {
            sample_rate_hz: self.engine_rate,
            frames_per_point: self.frames_per_point,
            lanes: Self::LANES
                .iter()
                .zip(self.peaks)
                .map(|(&(_, kind), peaks)| (kind, peaks.into_iter().map(peak_byte).collect()))
                .collect(),
        }
    }
}

/// The four stem lanes of whole stems' waveform (see [`StemWaveform`]).
#[cfg(test)]
pub(crate) fn stem_waveform(
    stems: &StemAudio,
    engine_rate: u32,
    frames_per_point: u32,
) -> Waveform {
    let frames = stems
        .stems
        .first()
        .and_then(|(_, c)| c.first())
        .map_or(0, Vec::len);
    let mut w = StemWaveform::new(frames, stems.sample_rate_hz, engine_rate, frames_per_point);
    w.push(&stems.stems);
    w.finish()
}

/// The level of the residual between the four stems summed and the file, built piece by piece.
pub(crate) struct Residual {
    /// Per channel: error and signal energy.
    sums: Vec<(f64, f64)>,
}

impl Residual {
    /// For a file of `channels` channels.
    pub(crate) fn new(channels: usize) -> Self {
        Self {
            sums: vec![(0.0, 0.0); channels],
        }
    }

    /// Takes the next piece of the stems and of the file.
    pub(crate) fn push(&mut self, stems: &[(Stem, Vec<Vec<f32>>)], mix: &[&[f32]]) {
        for (c, (m, (err, sig))) in mix.iter().zip(self.sums.iter_mut()).enumerate() {
            for (i, &x) in m.iter().enumerate() {
                let sum: f32 = stems
                    .iter()
                    .filter_map(|(_, ch)| ch.get(c).and_then(|v| v.get(i)))
                    .sum();
                *err += f64::from(sum - x).powi(2);
                *sig += f64::from(x).powi(2);
            }
        }
    }

    /// In dB against the file (the worst channel); -inf when they sum exactly.
    pub(crate) fn db(&self) -> f64 {
        let mut worst = f64::NEG_INFINITY;
        for &(err, sig) in &self.sums {
            if sig > 0.0 && err > 0.0 {
                worst = worst.max(10.0 * (err / sig).log10());
            }
        }
        worst
    }
}

/// The level of the residual between whole stems summed and the file (see [`Residual`]).
#[cfg(test)]
pub(crate) fn residual_db(stems: &StemAudio, mix: &[Vec<f32>]) -> f64 {
    let mut r = Residual::new(mix.len());
    let views: Vec<&[f32]> = mix.iter().map(Vec::as_slice).collect();
    r.push(&stems.stems, &views);
    r.db()
}

/// What the job measures of stored stems: the stems layer, the stem waveforms and the
/// residual against the file (dB).
pub(crate) struct Measured {
    /// Each stem's level per beat.
    pub(crate) layer: dj_core::stems::StemLayer,
    /// The four stem lanes.
    pub(crate) waveform: Waveform,
    /// The four summed against the file, dB.
    pub(crate) residual_db: f64,
}

/// Measures `track`'s stored stems by `separator`, reading them in step with the file in
/// pieces (nothing that grows with the track is held but the layer's block powers and the
/// waveform's points): bit for bit what loading them whole and measuring would give.
pub(crate) fn measure_stored(
    store: &FsStemStore,
    track: &StemTrack,
    separator: &str,
    engine_rate: u32,
    frames_per_point: u32,
) -> anyhow::Result<Measured> {
    let mut pieces = store
        .pieces(track.id, separator)?
        .ok_or_else(|| anyhow::anyhow!("the stems were not stored"))?;
    let channels = pieces.channels();
    let mut meter = dj_analysis::stem_layer::StemMeter::new(channels, pieces.sample_rate_hz());
    let mut wave = StemWaveform::new(
        pieces.frames() as usize,
        pieces.sample_rate_hz(),
        engine_rate,
        frames_per_point,
    );
    let mut residual = Residual::new(channels);
    let mut failed: Option<anyhow::Error> = None;
    let decoded = file_decoder().decode_pieces(&track.path, &mut |rate, mix| {
        let mut step = || -> anyhow::Result<()> {
            let four = pieces.next(rate, mix)?;
            for (stem, ch) in four {
                let views: Vec<&[f32]> = ch.iter().map(Vec::as_slice).collect();
                meter.push(*stem, &views)?;
            }
            wave.push(four);
            residual.push(four, mix);
            Ok(())
        };
        step().map_err(|e| {
            failed = Some(e);
            dj_core::decode::DecodeError::Corrupt("stems".into())
        })
    });
    if let Some(e) = failed {
        return Err(e);
    }
    decoded.map_err(|e| anyhow::anyhow!("{}: {e}", track.path.display()))?;
    pieces.finish()?;
    Ok(Measured {
        layer: meter.finish(separator, &track.beats.times()),
        waveform: wave.finish(),
        residual_db: residual.db(),
    })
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
        // For `dj audit --plan-only` only (TX-10): plan as if the measured stems were stored,
        // which a planner needs and a render does not have.
        let layer_only = std::env::var_os("DJ_PLAN_WITH_STEM_LAYER").is_some();
        tracks
            .iter()
            .copied()
            .filter(|id| with_layer.contains(id) && (layer_only || store.contains(*id, &separator)))
            .collect()
    }

    /// Fills each track's activity into its analysis when a set starts (AN-03): from the
    /// stems layer for tracks in `ready` whose layer was measured on the analysis's grid,
    /// else from Apple's analysis where it is stored (ST-06, `analysis.stems.system_activity`),
    /// else from our own split (which knows no vocals, so vocal fields stay unknown). With
    /// the vocals known, the hook and section labels are made again (AN-04). Returns
    /// the vocal lines (start, end in seconds) of the tracks whose source knows the vocals,
    /// with that source. Tracks whose analysis stays in the library are filled as it is read
    /// ([`crate::stored::StoredAnalyses`]), from the sources [`Separation::fill_sources`]
    /// pins for them.
    pub(crate) fn fill_activity(
        config: &Config,
        models: &Path,
        db: &Path,
        plan: &mut [dj_planner::PlanTrack],
        ready: &HashSet<TrackId>,
    ) -> std::collections::HashMap<TrackId, (Vec<(f64, f64)>, dj_server::VocalSource)> {
        let separator = separator_id(config, models).ok();
        let library = dj_library::Library::open(db).ok();
        let mut lines = std::collections::HashMap::new();
        for t in plan.iter_mut() {
            let id = t.id;
            let sources = FillSources {
                layer: ready.contains(&id),
                system: config.analysis.stems.system_activity,
            };
            let mut found = None;
            t.update_held(|analysis| {
                found = fill_one(
                    config,
                    separator.as_deref(),
                    library.as_ref(),
                    id,
                    analysis,
                    sources,
                );
            });
            if let Some((spans, source)) = found {
                // The planner leaves and enters around the same lines the audit judges (TX-05).
                t.vocal_lines = Some(spans.as_slice().into());
                lines.insert(id, (spans, source));
            }
        }
        lines
    }

    /// Where each of `ids` takes its activity from, decided as a set takes it (AN-03, ST-06):
    /// its stems layer if it is in `ready`; Apple's analysis if that is on and stored for it
    /// now; else our own split. What arrives later (stems, Apple's answer) changes nothing
    /// about its analysis in this set, as for a track whose analysis is held.
    pub(crate) fn fill_sources(
        config: &Config,
        db: &Path,
        ids: &[TrackId],
        ready: &HashSet<TrackId>,
    ) -> std::collections::HashMap<TrackId, FillSources> {
        use dj_core::stems::SYSTEM_ACTIVITY_SOURCE;
        let system: HashSet<TrackId> = if config.analysis.stems.system_activity {
            dj_library::Library::open(db)
                .and_then(|lib| lib.system_activity_tracks(SYSTEM_ACTIVITY_SOURCE))
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        ids.iter()
            .map(|id| {
                (
                    *id,
                    FillSources {
                        layer: ready.contains(id),
                        system: system.contains(id),
                    },
                )
            })
            .collect()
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

    /// Separates and measures every track of `tracks` whose stems are not ready, one after
    /// another on this thread, as the background job would (offline: an audit of a folder
    /// with stems, TX-06). Tracks are taken in the order given; one another process finished
    /// meanwhile is skipped. Returns how many were made and how many failed.
    ///
    /// # Errors
    ///
    /// When the configuration has no separator or the library cannot be opened.
    #[cfg(feature = "research-models")]
    pub(crate) fn run_now(
        config: &Config,
        models: &Path,
        db: &Path,
        tracks: &[StemTrack],
        progress: &mut dyn FnMut(&StemTrack, Option<&anyhow::Error>),
    ) -> anyhow::Result<(usize, usize)> {
        let separator = separator_id(config, models).map_err(|e| anyhow::anyhow!(e))?;
        let store = store_for(db);
        let (tx, _changes) = mpsc::channel();
        let mut job = Job {
            splitter: Splitter::new(config, models),
            separator: separator.clone(),
            shared: Arc::new(Mutex::new(Shared::default())),
            stop: Arc::new(AtomicBool::new(false)),
            changes: tx,
            jobs: Scheduler::new(1),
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
        let mut lib = dj_library::Library::open(db)?;
        let ticket = job.jobs.register(JobKind::Separation);
        let (mut made, mut failed) = (0, 0);
        for t in tracks {
            let ready = lib
                .stem_layer(t.id, &separator)
                .ok()
                .flatten()
                .is_some_and(|l| l.beats == beats_digest(&t.beats.times()))
                && store.contains(t.id, &separator);
            if ready {
                continue;
            }
            match job.make(t, &mut lib, &ticket) {
                Ok(_) => {
                    made += 1;
                    progress(t, None);
                }
                Err(e) => {
                    failed += 1;
                    progress(t, Some(&e));
                }
            }
        }
        job.splitter.unload();
        Ok((made, failed))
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
                        .is_some_and(|layer| layer.beats == beats_digest(&t.beats.times()))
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
        if !self.store.contains(t.id, &self.separator) {
            let stop = Arc::clone(&self.stop);
            let mut between = || ticket.checkpoint_unless(&stop);
            if !self
                .splitter
                .split(t, &self.store, &self.separator, &mut between)?
            {
                return Ok(false);
            }
        }
        // Measured in step with the file, piece by piece: neither the file nor the four stems
        // are held whole (they were, until ST-04's job was streamed).
        let m = measure_stored(
            &self.store,
            t,
            &self.separator,
            self.engine_rate,
            self.frames_per_point,
        )?;
        tracing::debug!(
            "stems of {}: residual {:.1} dB",
            t.path.display(),
            m.residual_db
        );
        lib.store_stem_layer(t.id, &m.layer)?;
        lib.store_waveform(
            t.id,
            &waveform_key(&self.waveform_key, &self.separator),
            &m.waveform.to_bytes(),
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

    /// Deterministic noise.
    fn noise(seed: u32, frames: usize, amp: f32) -> Vec<f32> {
        let mut x = seed.wrapping_mul(2_654_435_761).max(1);
        (0..frames)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                amp * ((x as f32 / u32::MAX as f32) * 2.0 - 1.0)
            })
            .collect()
    }

    fn write_wav(path: &Path, channels: &[Vec<f32>], float: bool) {
        let spec = hound::WavSpec {
            channels: channels.len() as u16,
            sample_rate: 44_100,
            bits_per_sample: if float { 32 } else { 16 },
            sample_format: if float {
                hound::SampleFormat::Float
            } else {
                hound::SampleFormat::Int
            },
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..channels[0].len() {
            for c in channels {
                if float {
                    w.write_sample(c[i]).unwrap();
                } else {
                    w.write_sample((c[i] * 32_767.0) as i16).unwrap();
                }
            }
        }
        w.finalize().unwrap();
    }

    /// The `folder` separator streamed stores the files the whole-track path stored (the
    /// stems decoded whole, mapped to the file's channels, cut or padded, then saved), and the
    /// stems measured in step with the file are what loading them whole and measuring gives.
    #[test]
    fn the_streamed_job_stores_and_measures_what_the_whole_track_path_did() {
        use dj_core::stems::StemStore;
        let tmp = tempfile::tempdir().unwrap();
        let frames = 100_000;
        let mix = vec![noise(1, frames, 0.5), noise(2, frames, 0.5)];
        let file = tmp.path().join("song.wav");
        write_wav(&file, &mix, false);
        let stems_dir = tmp.path().join("stems");
        std::fs::create_dir_all(stems_dir.join("song")).unwrap();
        // Vocals mono and short; drums above full scale and long; bass stereo, exact.
        let vocals = vec![noise(3, frames - 5_000, 0.3)];
        let drums = vec![noise(4, frames + 3_000, 1.6), noise(5, frames + 3_000, 1.6)];
        let bass = vec![noise(6, frames, 0.2), noise(7, frames, 0.2)];
        for (name, ch) in [("vocals", &vocals), ("drums", &drums), ("bass", &bass)] {
            write_wav(
                &stems_dir.join("song").join(format!("{name}.wav")),
                ch,
                true,
            );
        }
        let track = StemTrack {
            id: TrackId(dj_core::ids::Digest::of_bytes(b"song")),
            path: file.clone(),
            beats: Beats::Times((0..40).map(|b| f64::from(b) * 0.05).collect()),
        };
        let store = FsStemStore::new(tmp.path().join("store"));
        assert!(folder_into_store(&stems_dir, &track, &store, "folder:1", &mut || true).unwrap());
        // The whole-track path, as the job ran it before (ST-04).
        let audio = file_decoder().decode(&file).unwrap();
        let mut whole = Vec::new();
        for stem in dj_library::stems::STORED_STEMS {
            let path = stems_dir.join("song").join(format!("{}.wav", stem.name()));
            let mut channels = file_decoder().decode(&path).unwrap().channels;
            while channels.len() < 2 {
                channels.push(channels[0].clone());
            }
            for c in &mut channels {
                c.resize(audio.frames(), 0.0);
            }
            whole.push((stem, channels));
        }
        let whole = StemAudio {
            sample_rate_hz: 44_100,
            stems: whole,
        };
        let reference = FsStemStore::new(tmp.path().join("reference"));
        reference.save(track.id, "folder:1", &whole).unwrap();
        for stem in dj_library::stems::STORED_STEMS {
            let rel = |s: &FsStemStore| {
                let entry = s.stored(track.id, "folder:1").unwrap().unwrap();
                let (_, path, scale) = entry.files.into_iter().find(|f| f.0 == stem).unwrap();
                (std::fs::read(path).unwrap(), scale)
            };
            assert!(rel(&store) == rel(&reference), "{}", stem.name());
        }
        // Measured streamed against measured whole.
        let m = measure_stored(&store, &track, "folder:1", 48_000, 256).unwrap();
        let loaded = store
            .load(track.id, "folder:1", 44_100, &audio.channels)
            .unwrap()
            .unwrap();
        let layer =
            dj_analysis::stem_layer::stem_layer(&loaded, "folder:1", &track.beats.times()).unwrap();
        assert_eq!(m.layer, layer);
        assert_eq!(m.waveform, stem_waveform(&loaded, 48_000, 256));
        assert_eq!(
            m.residual_db.to_bits(),
            residual_db(&loaded, &audio.channels).to_bits()
        );
        assert!(m.residual_db < -90.0, "{}", m.residual_db);
        // A stop between stems stores nothing.
        let other = FsStemStore::new(tmp.path().join("stopped"));
        assert!(!folder_into_store(&stems_dir, &track, &other, "folder:1", &mut || false).unwrap());
        assert!(!other.contains(track.id, "folder:1"));
    }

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

/// Which sources a track's activity may be filled from (AN-03, ST-06), decided when it joins
/// a set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FillSources {
    /// Its stems layer, where it was measured on the analysis' grid.
    pub(crate) layer: bool,
    /// Apple's analysis, where stored.
    pub(crate) system: bool,
}

/// Fills one track's activity into `analysis` (see [`Separation::fill_activity`]) from the
/// first of `sources` that has it, else from its own mix map. Returns its vocal lines (start,
/// end in seconds) and their source, when that source knows the vocals.
pub(crate) fn fill_one(
    config: &Config,
    separator: Option<&str>,
    library: Option<&dj_library::Library>,
    id: TrackId,
    analysis: &mut dj_core::analysis::TrackAnalysis,
    sources: FillSources,
) -> Option<(Vec<(f64, f64)>, dj_server::VocalSource)> {
    use dj_analysis::activity::{apply, from_frames, from_mix_map, from_stem_layer};
    use dj_core::stems::SYSTEM_ACTIVITY_SOURCE;
    let cfg = &config.analysis.stems.activity;
    let grid = analysis.grid.as_ref()?;
    let beats: Vec<f64> = grid.beats.iter().map(|b| b.time_s).collect();
    let layer = match (separator, library) {
        (Some(sep), Some(lib)) if sources.layer => lib
            .stem_layer(id, sep)
            .ok()
            .flatten()
            .filter(|l| l.beats == beats_digest(&beats)),
        _ => None,
    };
    // Without stems, Apple's analysis where it was stored (ST-06), else our own split.
    let system = match (&layer, library) {
        (None, Some(lib)) if sources.system => lib
            .system_activity(id, SYSTEM_ACTIVITY_SOURCE)
            .ok()
            .flatten(),
        _ => None,
    };
    let activity = match (&layer, &system) {
        (Some(l), _) => from_stem_layer(l, SeparatorGrade::Playback, &beats, cfg),
        (None, Some(f)) => from_frames(f, &beats, cfg),
        (None, None) => from_mix_map(analysis.mix_map.as_ref()?, cfg),
    };
    let found = activity.vocal_lines.as_ref().map(|found| {
        // Only the stems and the system's analysis know the vocals (our own split does not).
        let source = if layer.is_some() {
            dj_server::VocalSource::Stems
        } else {
            dj_server::VocalSource::System
        };
        let spans: Vec<(f64, f64)> = found.iter().map(|l| (l.start_s, l.end_s)).collect();
        (spans, source)
    });
    apply(analysis, &activity, cfg);
    if found.is_some() {
        // The vocals are known now: the hook and the section labels are chosen again with
        // them (AN-04).
        dj_analysis::events::describe(analysis, &config.analysis.events);
    }
    found
}

//! The track library: SQLite index, content hashing, analysis cache and the analysis job table
//! (ADR 0011).
//!
//! A track is the BLAKE3 hash of its file. Files are remembered by `(path, size, mtime)`, so a
//! re-scan of an unchanged folder hashes nothing. An analysis is current when its cache key
//! (analyzer version, analysis-config fingerprint, decoder, beat tracker and key detector)
//! matches; anything else is queued. Workers claim jobs transactionally; a job whose worker
//! died is re-queued, and after the configured number of attempts the track is recorded as
//! failed and stays playable with a plain crossfade only.

pub mod stems;
pub use stems::FsStemStore;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use dj_core::analysis::{AnalysisFailure, AnalysisOutcome, AnalysisProvenance, TrackSummary};
use dj_core::ids::{Digest, TrackId};
use rusqlite::{Connection, OptionalExtension, params};

/// The `meta` key listing analysis workers asked to leave.
const RETIRED_WORKERS: &str = "retired_workers";

/// Schema version stored in the `meta` table.
pub const SCHEMA_VERSION: u32 = 1;

/// Library errors.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    /// SQLite failed.
    #[error("library database: {0}")]
    Sql(#[from] rusqlite::Error),
    /// Reading a file failed.
    #[error("reading {path}: {source}")]
    Io {
        /// File.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// A stored analysis could not be (de)serialized.
    #[error("stored analysis is malformed: {0}")]
    Json(#[from] serde_json::Error),
    /// The database was created by a newer, incompatible build.
    #[error("library schema version {found} is newer than this build supports ({SCHEMA_VERSION})")]
    SchemaTooNew {
        /// Version found.
        found: u32,
    },
}

type Result<T> = std::result::Result<T, LibraryError>;

/// Everything that makes an analysis result stale when it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheKeyParts {
    /// Analysis code version.
    pub analyzer_version: u32,
    /// Fingerprint of the analysis configuration.
    pub config_fingerprint: Digest,
    /// Decoder identity.
    pub decoder: String,
    /// Beat tracker that would run now.
    pub beat_tracker: String,
    /// Key detector identity.
    pub key_detector: String,
}

impl CacheKeyParts {
    /// The cache key: a digest over all parts.
    pub fn key(&self) -> String {
        let text = format!(
            "{}|{}|{}|{}|{}",
            self.analyzer_version,
            self.config_fingerprint,
            self.decoder,
            self.beat_tracker,
            self.key_detector
        );
        Digest::of_bytes(text.as_bytes()).to_hex()
    }

    /// The provenance a failure under this key is recorded with.
    pub fn provenance(&self) -> AnalysisProvenance {
        AnalysisProvenance {
            analyzer_version: self.analyzer_version,
            config_fingerprint: self.config_fingerprint,
            decoder: self.decoder.clone(),
            beat_tracker: self.beat_tracker.clone(),
            key_detector: self.key_detector.clone(),
        }
    }
}

/// What a scan did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Audio files found.
    pub files: usize,
    /// Files hashed because they were new or changed.
    pub hashed: usize,
    /// Distinct tracks among the files found.
    pub tracks: usize,
}

/// A claimed analysis job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// Track to analyze.
    pub track_id: TrackId,
    /// File to read.
    pub path: PathBuf,
    /// Cache key the result must be stored under.
    pub cache_key: String,
    /// Attempts so far, including this one.
    pub attempts: u32,
}

/// Job counts by state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JobCounts {
    /// Waiting for a worker.
    pub queued: usize,
    /// Claimed by a worker.
    pub running: usize,
    /// Failed for good.
    pub failed: usize,
}

/// Stored analyses by outcome.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutcomeCounts {
    /// Tracks with a complete analysis.
    pub complete: usize,
    /// Tracks whose analysis failed for good.
    pub failed: usize,
}

/// A track row.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackRow {
    /// Identity.
    pub track_id: TrackId,
    /// A path the track was found at.
    pub path: PathBuf,
    /// Stored analysis, if any.
    pub outcome: Option<AnalysisOutcome>,
}

/// A track's stored outcome as start-up reads it (PF-06): the summary of a complete analysis.
#[derive(Clone, Debug, PartialEq)]
pub enum StoredSummary {
    /// The analysis is complete: its summary.
    Complete(Box<TrackSummary>),
    /// Analysis failed for good (the track plays with a plain crossfade).
    Failed,
}

/// Where one track of a folder stands, without its analysis (PF-03): what the live process
/// polls to see which tracks are ready to join a set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderTrack {
    /// Identity.
    pub track_id: TrackId,
    /// Its file under the folder (the first by path).
    pub path: PathBuf,
    /// The cache key of its stored analysis, if any.
    pub cache_key: Option<String>,
    /// Its analysis job, if one is queued, running or failed for good.
    pub job: Option<JobState>,
}

impl FolderTrack {
    /// Whether the track's analysis is done under `key`: stored under it, and no job is queued
    /// or running for it. A track whose analysis failed for good is done (it plays with a plain
    /// crossfade).
    pub fn ready(&self, key: &str) -> bool {
        self.cache_key.as_deref() == Some(key) && matches!(self.job, None | Some(JobState::Failed))
    }
}

/// A job's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    /// Waiting for a worker.
    Queued,
    /// Claimed by a worker.
    Running,
    /// Failed for good.
    Failed,
}

/// The library database.
pub struct Library {
    conn: Connection,
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn mtime_ns(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos() as i64)
}

fn parse_id(text: &str) -> Result<TrackId> {
    text.parse::<Digest>().map(TrackId).map_err(|_| {
        LibraryError::Sql(rusqlite::Error::InvalidColumnType(
            0,
            "track_id".to_owned(),
            rusqlite::types::Type::Text,
        ))
    })
}

impl Library {
    /// Opens (creating if needed) the library at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| LibraryError::Io {
                path: parent.to_owned(),
                source,
            })?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// An in-memory library (tests).
    pub fn in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(30))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS tracks (
                 track_id TEXT PRIMARY KEY,
                 path TEXT NOT NULL,
                 added_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS files (
                 path TEXT PRIMARY KEY,
                 size INTEGER NOT NULL,
                 mtime_ns INTEGER NOT NULL,
                 track_id TEXT NOT NULL REFERENCES tracks(track_id));
             CREATE TABLE IF NOT EXISTS analyses (
                 track_id TEXT PRIMARY KEY REFERENCES tracks(track_id),
                 cache_key TEXT NOT NULL,
                 outcome TEXT NOT NULL,
                 analyzed_at INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS jobs (
                 track_id TEXT PRIMARY KEY REFERENCES tracks(track_id),
                 path TEXT NOT NULL,
                 cache_key TEXT NOT NULL,
                 state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'failed')),
                 attempts INTEGER NOT NULL DEFAULT 0,
                 worker INTEGER,
                 claimed_at INTEGER,
                 last_error TEXT);
             CREATE TABLE IF NOT EXISTS model_outputs (
                 track_id TEXT NOT NULL REFERENCES tracks(track_id),
                 model TEXT NOT NULL,
                 output TEXT NOT NULL,
                 PRIMARY KEY (track_id, model));
             CREATE TABLE IF NOT EXISTS waveforms (
                 track_id TEXT NOT NULL REFERENCES tracks(track_id),
                 key TEXT NOT NULL,
                 data BLOB NOT NULL,
                 PRIMARY KEY (track_id, key));
             CREATE TABLE IF NOT EXISTS stem_layers (
                 track_id TEXT NOT NULL REFERENCES tracks(track_id),
                 separator TEXT NOT NULL,
                 version INTEGER NOT NULL,
                 layer TEXT NOT NULL,
                 PRIMARY KEY (track_id, separator));
             CREATE TABLE IF NOT EXISTS mashup_pairs (
                 vocal TEXT NOT NULL REFERENCES tracks(track_id),
                 music TEXT NOT NULL REFERENCES tracks(track_id),
                 version INTEGER NOT NULL,
                 inputs TEXT NOT NULL,
                 fits TEXT NOT NULL,
                 PRIMARY KEY (vocal, music));
             CREATE TABLE IF NOT EXISTS system_activity (
                 track_id TEXT NOT NULL REFERENCES tracks(track_id),
                 source TEXT NOT NULL,
                 frames TEXT NOT NULL,
                 PRIMARY KEY (track_id, source));",
        )?;
        Self::add_outcome_kind(&conn)?;
        Self::add_summary(&conn)?;
        let stored: Option<String> = conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'schema_version'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match stored.and_then(|v| v.parse::<u32>().ok()) {
            Some(v) if v > SCHEMA_VERSION => return Err(LibraryError::SchemaTooNew { found: v }),
            Some(_) => {}
            None => {
                conn.execute(
                    "INSERT INTO meta (key, value) VALUES ('schema_version', ?1)",
                    params![SCHEMA_VERSION.to_string()],
                )?;
            }
        }
        Ok(Self { conn })
    }

    /// The analyses' `kind` column (PF-06): `complete`, `failed`, or `missing` (a failure that
    /// only says the file was not found, retried when its folder is chosen again), in an index
    /// with the track and cache key. Start-up asks only these, and an analysis is about 150 KB
    /// of JSON: reading the outcomes to ask them took 40 s at 20,000 tracks.
    ///
    /// Added to a library made before it, and filled for rows written without it (by a build
    /// before it, which can still read and write the library: the column is only added).
    fn add_outcome_kind(conn: &Connection) -> Result<()> {
        let has_kind = conn
            .prepare("SELECT 1 FROM pragma_table_info('analyses') WHERE name = 'kind'")?
            .exists([])?;
        if !has_kind {
            conn.execute("ALTER TABLE analyses ADD COLUMN kind TEXT", [])?;
        }
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS analyses_kind ON analyses (track_id, cache_key, kind);
             UPDATE analyses SET kind = CASE
                 WHEN json_extract(outcome, '$.outcome') = 'complete' THEN 'complete'
                 WHEN outcome LIKE '%No such file or directory%' THEN 'missing'
                 ELSE 'failed' END
             WHERE kind IS NULL;",
        )?;
        Ok(())
    }

    /// The analyses' `summary` column (PF-06, ADR 0054): each complete analysis' compact
    /// [`TrackSummary`] as JSON, with its version in `summary_version`, so start-up reads a few
    /// hundred bytes a track instead of its whole analysis (about 150 KB).
    ///
    /// Added to a library made before it, and made for every complete analysis without one or
    /// with one of another version (written by an earlier build, which can still read and
    /// write the library: the columns are only added). An analysis that does not parse is
    /// left without one; reading it fails later as it did.
    fn add_summary(conn: &Connection) -> Result<()> {
        let has = |col: &str| -> Result<bool> {
            Ok(conn
                .prepare("SELECT 1 FROM pragma_table_info('analyses') WHERE name = ?1")?
                .exists([col])?)
        };
        if !has("summary")? {
            conn.execute("ALTER TABLE analyses ADD COLUMN summary TEXT", [])?;
        }
        if !has("summary_version")? {
            conn.execute(
                "ALTER TABLE analyses ADD COLUMN summary_version INTEGER",
                [],
            )?;
        }
        // The columns added after `outcome` sit behind it in each row: reading them from the
        // table walks the analysis' overflow pages (about 150 KB a row). This index holds them,
        // so start-up never reads an analysis it does not need.
        conn.execute(
            "CREATE INDEX IF NOT EXISTS analyses_summary
                 ON analyses (track_id, kind, summary_version, summary)",
            [],
        )?;
        // An earlier build that rewrites an analysis leaves the summary alone: dropped here, so
        // a summary never outlives the analysis it was made from. (This build writes both in
        // one statement; a summary it rewrites unchanged is dropped too, and made again.)
        conn.execute(
            "CREATE TRIGGER IF NOT EXISTS analyses_summary_follows
                 AFTER UPDATE OF outcome ON analyses
                 WHEN NEW.outcome IS NOT OLD.outcome AND NEW.summary IS OLD.summary
                 BEGIN
                     UPDATE analyses SET summary = NULL, summary_version = NULL
                         WHERE track_id = NEW.track_id;
                 END",
            [],
        )?;
        let stale: Vec<String> = conn
            .prepare(
                "SELECT track_id FROM analyses INDEXED BY analyses_summary
                 WHERE kind = 'complete' AND (summary_version IS NULL OR summary_version != ?1)",
            )?
            .query_map(params![TrackSummary::VERSION], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        // Each analysis is parsed and dropped in turn; the summaries are small.
        let mut made: Vec<(String, String)> = Vec::new();
        for id in stale {
            let text: Option<String> = conn
                .query_row(
                    "SELECT outcome FROM analyses WHERE track_id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(Ok(AnalysisOutcome::Complete(a))) =
                text.map(|t| serde_json::from_str::<AnalysisOutcome>(&t))
            {
                made.push((id, serde_json::to_string(&TrackSummary::of(&a))?));
            }
        }
        if made.is_empty() {
            return Ok(());
        }
        let tx = conn.unchecked_transaction()?;
        {
            let mut put = tx.prepare(
                "UPDATE analyses SET summary = ?2, summary_version = ?3 WHERE track_id = ?1",
            )?;
            for (id, json) in &made {
                put.execute(params![id, json, TrackSummary::VERSION])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Total row changes made through this connection (for no-op checks).
    pub fn total_changes(&self) -> u64 {
        self.conn.total_changes()
    }

    /// Finds audio files under `root` (by extension, via `accept`) and records new or changed
    /// ones. Unchanged files are not read. Files recorded under `root` that are no longer there
    /// (moved or deleted) are forgotten; their tracks and analyses stay, keyed by content.
    pub fn scan(&mut self, root: &Path, accept: &dyn Fn(&Path) -> bool) -> Result<ScanReport> {
        let mut files = Vec::new();
        collect_files(root, accept, &mut files)?;
        files.sort();
        let present: std::collections::BTreeSet<String> = files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let recorded: Vec<String> = {
            let mut stmt = self.conn.prepare("SELECT path FROM files")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<std::result::Result<_, _>>()?
        };
        let stale: Vec<&String> = recorded
            .iter()
            .filter(|p| Path::new(p.as_str()).starts_with(root) && !present.contains(*p))
            .collect();
        if !stale.is_empty() {
            let tx = self.conn.transaction()?;
            for p in stale {
                tx.execute("DELETE FROM files WHERE path = ?1", params![p])?;
            }
            tx.commit()?;
        }
        let mut report = ScanReport {
            files: files.len(),
            ..ScanReport::default()
        };
        let mut tracks = std::collections::BTreeSet::new();
        for path in files {
            let meta = std::fs::metadata(&path).map_err(|source| LibraryError::Io {
                path: path.clone(),
                source,
            })?;
            let size = meta.len() as i64;
            let mtime = mtime_ns(&meta);
            let key = path.to_string_lossy().into_owned();
            let known: Option<(i64, i64, String)> = self
                .conn
                .query_row(
                    "SELECT size, mtime_ns, track_id FROM files WHERE path = ?1",
                    params![key],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let track_id = match known {
                Some((s, m, id)) if s == size && m == mtime => parse_id(&id)?,
                _ => {
                    let id = hash_file(&path)?;
                    report.hashed += 1;
                    let tx = self.conn.transaction()?;
                    tx.execute(
                        "INSERT OR IGNORE INTO tracks (track_id, path, added_at) VALUES (?1, ?2, ?3)",
                        params![id.to_string(), key, now_unix()],
                    )?;
                    tx.execute(
                        "INSERT INTO files (path, size, mtime_ns, track_id) VALUES (?1, ?2, ?3, ?4)
                         ON CONFLICT(path) DO UPDATE SET size = ?2, mtime_ns = ?3, track_id = ?4",
                        params![key, size, mtime, id.to_string()],
                    )?;
                    tx.commit()?;
                    id
                }
            };
            tracks.insert(track_id);
        }
        report.tracks = tracks.len();
        Ok(report)
    }

    /// Queues every track under `root` whose stored analysis is missing or was made under a
    /// different cache key, analysed from its file under `root`. Tracks already queued or
    /// running under the same key are left alone. A stored failure that only says the file
    /// was not found (a stale path from a folder that moved) is retried: it says nothing about
    /// the audio. Jobs still queued for files outside `root` are dropped (a track also under
    /// `root` is queued again from its file there); choosing their folder queues them again. Returns the number of jobs created or reset.
    pub fn enqueue_stale(&mut self, key: &CacheKeyParts, root: &Path) -> Result<usize> {
        let cache_key = key.key();
        let prefix = root_prefix(root);
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM jobs WHERE state = 'queued' AND substr(path, 1, length(?1)) != ?1",
            params![prefix],
        )?;
        let stale: Vec<(String, String)> = {
            // Only tracks a current file under `root` points to, analysed from that file.
            let mut stmt = tx.prepare(
                // `kind` from its index: in the table it sits behind the analysis (PF-06).
                "SELECT f.track_id, MIN(f.path) FROM files f
                 LEFT JOIN analyses a INDEXED BY analyses_kind ON a.track_id = f.track_id
                 LEFT JOIN jobs j ON j.track_id = f.track_id
                 WHERE substr(f.path, 1, length(?2)) = ?2
                   AND (a.cache_key IS NULL OR a.cache_key != ?1 OR a.kind = 'missing')
                   AND (j.cache_key IS NULL OR j.cache_key != ?1 OR j.state = 'failed')
                 GROUP BY f.track_id ORDER BY MIN(f.path)",
            )?;
            stmt.query_map(params![cache_key, prefix], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<_, _>>()?
        };
        for (id, path) in &stale {
            tx.execute(
                "INSERT INTO jobs (track_id, path, cache_key, state, attempts)
                 VALUES (?1, ?2, ?3, 'queued', 0)
                 ON CONFLICT(track_id) DO UPDATE SET path = ?2, cache_key = ?3,
                     state = 'queued', attempts = 0, worker = NULL, claimed_at = NULL,
                     last_error = NULL",
                params![id, path, cache_key],
            )?;
        }
        tx.commit()?;
        Ok(stale.len())
    }

    /// A model's stored output for a track (JSON), under `model` (its identity: name, weights
    /// hash, and whatever else its output depends on). Kept across analysis versions: the
    /// model is most of an analysis' time, and its output depends only on the audio and the
    /// model.
    pub fn model_output(&self, track: TrackId, model: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT output FROM model_outputs WHERE track_id = ?1 AND model = ?2",
                params![track.to_string(), model],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Stores a model's output for a track (see [`Library::model_output`]).
    pub fn store_model_output(&mut self, track: TrackId, model: &str, output: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO model_outputs (track_id, model, output) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id, model) DO UPDATE SET output = ?3",
            params![track.to_string(), model, output],
        )?;
        Ok(())
    }

    /// A track's stored waveform (its byte layout, `dj_core::visuals::Waveform::to_bytes`)
    /// under `key` (version, points and crossovers), ADR 0028.
    pub fn waveform(&self, track: TrackId, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT data FROM waveforms WHERE track_id = ?1 AND key = ?2",
                params![track.to_string(), key],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Stores a track's waveform (see [`Library::waveform`]).
    pub fn store_waveform(&mut self, track: TrackId, key: &str, data: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO waveforms (track_id, key, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id, key) DO UPDATE SET data = ?3",
            params![track.to_string(), key, data],
        )?;
        Ok(())
    }

    /// Stores a track's stems layer (ST-04), replacing the one by the same separator.
    pub fn store_stem_layer(
        &mut self,
        track: TrackId,
        layer: &dj_core::stems::StemLayer,
    ) -> Result<()> {
        let json = serde_json::to_string(layer)?;
        self.conn.execute(
            "INSERT INTO stem_layers (track_id, separator, version, layer) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(track_id, separator) DO UPDATE SET version = ?3, layer = ?4",
            params![track.to_string(), layer.separator, layer.version, json],
        )?;
        Ok(())
    }

    /// A track's stems layer by `separator`, if one of the current version is stored.
    pub fn stem_layer(
        &self,
        track: TrackId,
        separator: &str,
    ) -> Result<Option<dj_core::stems::StemLayer>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT layer FROM stem_layers WHERE track_id = ?1 AND separator = ?2
                   AND version = ?3",
                params![
                    track.to_string(),
                    separator,
                    dj_core::stems::STEM_LAYER_VERSION
                ],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| serde_json::from_str(&j).map_err(LibraryError::from))
            .transpose()
    }

    /// Stores the mashup map's entries for the ordered pair (`vocal`, `music`) (TX-07),
    /// computed from inputs digested as `inputs`; an empty list records that nothing fits.
    pub fn store_mashup_pair(
        &mut self,
        vocal: TrackId,
        music: TrackId,
        inputs: &str,
        fits: &[dj_core::mashup::MashupFit],
    ) -> Result<()> {
        let json = serde_json::to_string(fits)?;
        self.conn.execute(
            "INSERT INTO mashup_pairs (vocal, music, version, inputs, fits) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(vocal, music) DO UPDATE SET version = ?3, inputs = ?4, fits = ?5",
            params![
                vocal.to_string(),
                music.to_string(),
                dj_core::mashup::MASHUP_MAP_VERSION,
                inputs,
                json
            ],
        )?;
        Ok(())
    }

    /// The mashup map's stored entries for (`vocal`, `music`), if they were computed by this
    /// version of the map from inputs digested as `inputs`.
    pub fn mashup_pair(
        &self,
        vocal: TrackId,
        music: TrackId,
        inputs: &str,
    ) -> Result<Option<Vec<dj_core::mashup::MashupFit>>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT fits FROM mashup_pairs WHERE vocal = ?1 AND music = ?2
                   AND version = ?3 AND inputs = ?4",
                params![
                    vocal.to_string(),
                    music.to_string(),
                    dj_core::mashup::MASHUP_MAP_VERSION,
                    inputs
                ],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| serde_json::from_str(&j).map_err(LibraryError::from))
            .transpose()
    }

    /// The tracks with a stems layer of the current version by `separator`.
    pub fn stem_layer_tracks(&self, separator: &str) -> Result<std::collections::HashSet<TrackId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id FROM stem_layers WHERE separator = ?1 AND version = ?2")?;
        let ids: Vec<String> = stmt
            .query_map(
                params![separator, dj_core::stems::STEM_LAYER_VERSION],
                |r| r.get(0),
            )?
            .collect::<std::result::Result<_, _>>()?;
        ids.iter().map(|s| parse_id(s)).collect()
    }

    /// Stores a track's activity frames from a system analysis (ST-06), replacing those of
    /// the same source. Made once per track and source: not again when the OS changes.
    pub fn store_system_activity(
        &mut self,
        track: TrackId,
        frames: &dj_core::stems::ActivityFrames,
    ) -> Result<()> {
        let json = serde_json::to_string(frames)?;
        self.conn.execute(
            "INSERT INTO system_activity (track_id, source, frames) VALUES (?1, ?2, ?3)
             ON CONFLICT(track_id, source) DO UPDATE SET frames = ?3",
            params![track.to_string(), frames.source, json],
        )?;
        Ok(())
    }

    /// A track's activity frames from the system analysis `source`, if stored.
    pub fn system_activity(
        &self,
        track: TrackId,
        source: &str,
    ) -> Result<Option<dj_core::stems::ActivityFrames>> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT frames FROM system_activity WHERE track_id = ?1 AND source = ?2",
                params![track.to_string(), source],
                |r| r.get(0),
            )
            .optional()?;
        json.map(|j| serde_json::from_str(&j).map_err(LibraryError::from))
            .transpose()
    }

    /// The tracks with activity frames from the system analysis `source` (ST-06), in one
    /// query (PF-06: a set start asks for every track).
    pub fn system_activity_tracks(
        &self,
        source: &str,
    ) -> Result<std::collections::HashSet<TrackId>> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id FROM system_activity WHERE source = ?1")?;
        let ids: Vec<String> = stmt
            .query_map(params![source], |r| r.get(0))?
            .collect::<std::result::Result<_, _>>()?;
        ids.iter().map(|s| parse_id(s)).collect()
    }

    /// Whether a track has activity frames from the system analysis `source`.
    pub fn has_system_activity(&self, track: TrackId, source: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM system_activity WHERE track_id = ?1 AND source = ?2",
                params![track.to_string(), source],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Claims the next queued job for `worker`, in path order: a folder's tracks are analysed
    /// in the same order every time, so its first set is the same every time (PF-03).
    pub fn claim_job(&mut self, worker: u32) -> Result<Option<Job>> {
        let row: Option<(String, String, String, u32)> = self
            .conn
            .query_row(
                "UPDATE jobs SET state = 'running', worker = ?1, claimed_at = ?2,
                     attempts = attempts + 1
                 WHERE track_id = (SELECT track_id FROM jobs WHERE state = 'queued'
                                   ORDER BY path, rowid LIMIT 1)
                 RETURNING track_id, path, cache_key, attempts",
                params![worker, now_unix()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        row.map(|(id, path, cache_key, attempts)| {
            Ok(Job {
                track_id: parse_id(&id)?,
                path: PathBuf::from(path),
                cache_key,
                attempts,
            })
        })
        .transpose()
    }

    /// Stores a finished analysis and removes its job.
    pub fn complete_job(&mut self, job: &Job, outcome: &AnalysisOutcome) -> Result<()> {
        let json = serde_json::to_string(outcome)?;
        let summary = match outcome {
            AnalysisOutcome::Complete(a) => Some(serde_json::to_string(&TrackSummary::of(a))?),
            AnalysisOutcome::Failed(_) => None,
        };
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO analyses (track_id, cache_key, outcome, analyzed_at, kind, summary,
                 summary_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(track_id) DO UPDATE SET cache_key = ?2, outcome = ?3, analyzed_at = ?4,
                 kind = ?5, summary = ?6, summary_version = ?7",
            params![
                job.track_id.to_string(),
                job.cache_key,
                json,
                now_unix(),
                outcome_kind(outcome),
                summary,
                summary.as_ref().map(|_| TrackSummary::VERSION)
            ],
        )?;
        tx.execute(
            "DELETE FROM jobs WHERE track_id = ?1",
            params![job.track_id.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Records a failed attempt. Below `max_attempts` the job is queued again; at the limit the
    /// failure is stored as the track's analysis outcome (playable, plain crossfade only).
    /// Returns true when the failure is permanent.
    pub fn fail_job(
        &mut self,
        job: &Job,
        error: &str,
        max_attempts: u32,
        key: &CacheKeyParts,
    ) -> Result<bool> {
        if job.attempts < max_attempts {
            self.conn.execute(
                "UPDATE jobs SET state = 'queued', worker = NULL, claimed_at = NULL,
                     last_error = ?2 WHERE track_id = ?1",
                params![job.track_id.to_string(), error],
            )?;
            return Ok(false);
        }
        let outcome = AnalysisOutcome::Failed(AnalysisFailure {
            reason: error.to_owned(),
            attempts: job.attempts,
            provenance: key.provenance(),
        });
        let json = serde_json::to_string(&outcome)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO analyses (track_id, cache_key, outcome, analyzed_at, kind, summary,
                 summary_version)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL)
             ON CONFLICT(track_id) DO UPDATE SET cache_key = ?2, outcome = ?3, analyzed_at = ?4,
                 kind = ?5, summary = NULL, summary_version = NULL",
            params![
                job.track_id.to_string(),
                job.cache_key,
                json,
                now_unix(),
                outcome_kind(&outcome)
            ],
        )?;
        tx.execute(
            "UPDATE jobs SET state = 'failed', worker = NULL, last_error = ?2 WHERE track_id = ?1",
            params![job.track_id.to_string(), error],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Returns jobs claimed by workers that are no longer alive to the queue, or fails them
    /// for good if they have used up their attempts. Returns how many were recovered.
    pub fn recover_orphans(
        &mut self,
        live_workers: &[u32],
        max_attempts: u32,
        key: &CacheKeyParts,
    ) -> Result<usize> {
        let running: Vec<(String, String, String, u32, Option<u32>)> = {
            let mut stmt = self.conn.prepare(
                "SELECT track_id, path, cache_key, attempts, worker FROM jobs WHERE state = 'running'",
            )?;
            stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<std::result::Result<_, _>>()?
        };
        let mut recovered = 0;
        for (id, path, cache_key, attempts, worker) in running {
            if worker.is_some_and(|w| live_workers.contains(&w)) {
                continue;
            }
            let job = Job {
                track_id: parse_id(&id)?,
                path: PathBuf::from(path),
                cache_key,
                attempts,
            };
            self.fail_job(
                &job,
                "analysis worker exited unexpectedly",
                max_attempts,
                key,
            )?;
            recovered += 1;
        }
        Ok(recovered)
    }

    /// Puts every running job back in the queue without counting the attempt: its worker was
    /// stopped on purpose (another folder was chosen), not by the track.
    pub fn release_running(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE jobs SET state = 'queued', worker = NULL, claimed_at = NULL,
                 attempts = MAX(attempts - 1, 0)
             WHERE state = 'running'",
            [],
        )?)
    }

    /// Puts `track`'s job back in the queue without counting the attempt, if worker `worker`
    /// is still running it: the worker was asked to end (its parent went, or SIGTERM), not
    /// ended by the track. Returns whether a job was put back.
    pub fn release_job(&mut self, track: TrackId, worker: u32) -> Result<bool> {
        Ok(self.conn.execute(
            "UPDATE jobs SET state = 'queued', worker = NULL, claimed_at = NULL,
                 attempts = MAX(attempts - 1, 0)
             WHERE track_id = ?1 AND worker = ?2 AND state = 'running'",
            params![track.to_string(), worker],
        )? > 0)
    }

    /// Job counts by state.
    pub fn job_counts(&self) -> Result<JobCounts> {
        let mut counts = JobCounts::default();
        let mut stmt = self
            .conn
            .prepare("SELECT state, COUNT(*) FROM jobs GROUP BY state")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows {
            let (state, n) = row?;
            let n = n as usize;
            match state.as_str() {
                "queued" => counts.queued = n,
                "running" => counts.running = n,
                "failed" => counts.failed = n,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// How many tracks some current file points to have a complete stored analysis, and how
    /// many failed for good: counted in the database, without reading the analyses.
    pub fn outcome_counts(&self) -> Result<OutcomeCounts> {
        let mut counts = OutcomeCounts::default();
        let mut stmt = self.conn.prepare(
            "SELECT a.kind, COUNT(DISTINCT f.track_id)
             FROM files f JOIN analyses a INDEXED BY analyses_summary ON a.track_id = f.track_id
             GROUP BY 1",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (outcome, n) = row?;
            match outcome.as_deref() {
                Some("complete") => counts.complete += n as usize,
                Some("failed" | "missing") => counts.failed += n as usize,
                _ => {}
            }
        }
        Ok(counts)
    }

    /// Every track some current file points to, with its stored analysis, ordered by path.
    pub fn tracks(&self) -> Result<Vec<TrackRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.track_id, MIN(f.path) AS p, a.outcome FROM files f
             LEFT JOIN analyses a ON a.track_id = f.track_id
             GROUP BY f.track_id ORDER BY p",
        )?;
        let rows: Vec<(String, String, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<std::result::Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, path, outcome)| {
                Ok(TrackRow {
                    track_id: parse_id(&id)?,
                    path: PathBuf::from(path),
                    outcome: outcome.map(|o| serde_json::from_str(&o)).transpose()?,
                })
            })
            .collect()
    }

    /// Every track with a file under `root`, with that file (the first by path) and its stored
    /// analysis, ordered by path. A track also found elsewhere (a copy, or its old place
    /// before a move) is listed with its file under `root`.
    pub fn tracks_under(&self, root: &Path) -> Result<Vec<TrackRow>> {
        // Only files under `root` are read (an analysis is about 150 KB of JSON: a library
        // with other folders in it would otherwise parse all of them, PF-06).
        let mut stmt = self.conn.prepare(
            "SELECT f.track_id, f.path, a.outcome FROM files f
             LEFT JOIN analyses a ON a.track_id = f.track_id
             WHERE substr(f.path, 1, length(?1)) = ?1
             ORDER BY f.path",
        )?;
        // Each analysis is parsed as its row arrives and its text dropped: collecting every
        // row's JSON first held all of it at once (750 MB at 5,000 tracks), and a track found
        // twice is parsed once.
        let mut rows = stmt.query(params![root_prefix(root)])?;
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let path = PathBuf::from(row.get::<_, String>(1)?);
            if !path.starts_with(root) || !seen.insert(id.clone()) {
                continue;
            }
            let outcome = match row.get_ref(2)? {
                rusqlite::types::ValueRef::Text(t) | rusqlite::types::ValueRef::Blob(t) => {
                    Some(serde_json::from_slice(t)?)
                }
                _ => None,
            };
            out.push(TrackRow {
                track_id: parse_id(&id)?,
                path,
                outcome,
            });
        }
        Ok(out)
    }

    /// Every track with a file under `root`, in path order, with the cache key of its stored
    /// analysis and its job's state, without reading any analysis (PF-03).
    pub fn folder_tracks(&self, root: &Path) -> Result<Vec<FolderTrack>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.track_id, f.path, a.cache_key, j.state FROM files f
             LEFT JOIN analyses a ON a.track_id = f.track_id
             LEFT JOIN jobs j ON j.track_id = f.track_id
             WHERE substr(f.path, 1, length(?1)) = ?1
             ORDER BY f.path",
        )?;
        let mut rows = stmt.query(params![root_prefix(root)])?;
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let path = PathBuf::from(row.get::<_, String>(1)?);
            if !path.starts_with(root) || !seen.insert(id.clone()) {
                continue;
            }
            let job = match row.get::<_, Option<String>>(3)?.as_deref() {
                Some("queued") => Some(JobState::Queued),
                Some("running") => Some(JobState::Running),
                Some("failed") => Some(JobState::Failed),
                _ => None,
            };
            out.push(FolderTrack {
                track_id: parse_id(&id)?,
                path,
                cache_key: row.get(2)?,
                job,
            });
        }
        Ok(out)
    }

    /// A track's stored outcome without its analysis (PF-06): the summary of a complete one,
    /// or that it failed; `None` when nothing is stored. A complete analysis whose summary is
    /// missing (written by an earlier build while this one had it open) is summarized now.
    pub fn summary(&self, track: TrackId) -> Result<Option<StoredSummary>> {
        let row: Option<(String, Option<String>, Option<u32>)> = self
            .conn
            .query_row(
                "SELECT kind, summary, summary_version FROM analyses INDEXED BY analyses_summary
                 WHERE track_id = ?1",
                params![track.to_string()],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((kind, summary, version)) = row else {
            return Ok(None);
        };
        if kind != "complete" {
            return Ok(Some(StoredSummary::Failed));
        }
        if let (Some(json), Some(TrackSummary::VERSION)) = (summary, version) {
            return Ok(Some(StoredSummary::Complete(Box::new(
                serde_json::from_str(&json)?,
            ))));
        }
        Ok(match self.outcome(track)? {
            Some(AnalysisOutcome::Complete(a)) => {
                Some(StoredSummary::Complete(Box::new(TrackSummary::of(&a))))
            }
            Some(AnalysisOutcome::Failed(_)) => Some(StoredSummary::Failed),
            None => None,
        })
    }

    /// A track's stored analysis outcome, if any.
    pub fn outcome(&self, track: TrackId) -> Result<Option<AnalysisOutcome>> {
        let text: Option<String> = self
            .conn
            .query_row(
                "SELECT outcome FROM analyses WHERE track_id = ?1",
                params![track.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(text.map(|t| serde_json::from_str(&t)).transpose()?)
    }

    /// Asks analysis workers `ids` to leave after the track they are on (PF-03: a set started
    /// while the folder was analysed with every worker, and one is enough beside it). Replaces
    /// the previous list; an empty list retires nobody.
    pub fn retire_workers(&mut self, ids: &[u32]) -> Result<()> {
        let list = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        self.set_meta(RETIRED_WORKERS, &list)
    }

    /// A value kept in the library's `meta` table under `key`, if any.
    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", params![key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Keeps `value` under `key` in the library's `meta` table (not `schema_version`, which the
    /// library owns).
    pub fn set_meta(&mut self, key: &str, value: &str) -> Result<()> {
        if key == "schema_version" {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    /// Whether worker `id` was asked to leave ([`Library::retire_workers`]).
    pub fn is_retired(&self, id: u32) -> Result<bool> {
        let list = self.meta(RETIRED_WORKERS)?;
        Ok(list.is_some_and(|l| l.split(',').any(|w| w.parse() == Ok(id))))
    }

    /// When each analysis was stored (unix seconds), keyed by track (for no-op checks).
    pub fn analysis_times(&self) -> Result<Vec<(TrackId, i64)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_id, analyzed_at FROM analyses ORDER BY track_id")?;
        let rows: Vec<(String, i64)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<_, _>>()?;
        rows.into_iter()
            .map(|(id, t)| Ok((parse_id(&id)?, t)))
            .collect()
    }
}

fn collect_files(dir: &Path, accept: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) -> Result<()> {
    let entries = std::fs::read_dir(dir).map_err(|source| LibraryError::Io {
        path: dir.to_owned(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| LibraryError::Io {
            path: dir.to_owned(),
            source,
        })?;
        let path = entry.path();
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let ty = entry.file_type().map_err(|source| LibraryError::Io {
            path: path.clone(),
            source,
        })?;
        if ty.is_dir() {
            collect_files(&path, accept, out)?;
        } else if ty.is_file() && accept(&path) {
            out.push(path);
        }
    }
    Ok(())
}

/// BLAKE3 of a file's bytes.
pub fn hash_file(path: &Path) -> Result<TrackId> {
    use std::io::Read;
    let io = |source| LibraryError::Io {
        path: path.to_owned(),
        source,
    };
    let mut file = std::fs::File::open(path).map_err(io)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).map_err(io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(TrackId(Digest::from_bytes(*hasher.finalize().as_bytes())))
}

/// The `kind` column's value for an outcome (see `Library::add_outcome_kind`).
fn outcome_kind(outcome: &AnalysisOutcome) -> &'static str {
    match outcome {
        AnalysisOutcome::Complete(_) => "complete",
        AnalysisOutcome::Failed(f) if f.reason.contains("No such file or directory") => "missing",
        AnalysisOutcome::Failed(_) => "failed",
    }
}

/// `root` as a path prefix that matches only paths inside it (`/a/b/`, not `/a/bc`).
fn root_prefix(root: &Path) -> String {
    let mut p = root.to_string_lossy().into_owned();
    if !p.ends_with('/') {
        p.push('/');
    }
    p
}

#[cfg(test)]
mod tests;

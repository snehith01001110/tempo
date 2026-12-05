//! Analyses that stay in the library until the set needs them (PF-06, ADR 0054).
//!
//! A live set keeps every track's summary in memory and reads a track's full analysis (about
//! 150 KB of JSON) only when the planner, a record or a screen asks for it. Each read fills the
//! track's activity as a held analysis is filled when the set takes the track
//! ([`crate::stems::Separation::fill_activity`]), from the sources pinned for it then, so the
//! analysis is the same however often it is read.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use dj_core::analysis::AnalysisOutcome;
use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_library::Library;
use dj_planner::{AnalysisSource, Loaded};

use crate::stems::FillSources;

/// How many analyses read last are kept, besides the planner's own cache: the songs a
/// screen, a record and the transition details ask for again and again.
const RECENT: usize = 16;

/// A loaded analysis with where its vocal lines came from.
type Read = (Loaded, Option<dj_server::VocalSource>);

/// Reads analyses from the library, filled for the set.
pub(crate) struct StoredAnalyses {
    db: PathBuf,
    config: Config,
    /// The configured separator's id, if the build has one (its stems layers).
    separator: Option<String>,
    /// The library, opened at the first read.
    library: Mutex<Option<Library>>,
    /// Where each track's activity comes from, pinned when it joined the set.
    sources: Mutex<HashMap<TrackId, FillSources>>,
    /// The last analyses read, most recent last.
    recent: Mutex<VecDeque<(TrackId, Read)>>,
}

impl std::fmt::Debug for StoredAnalyses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredAnalyses")
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl StoredAnalyses {
    /// Analyses of the library `db`, filled as `config` says.
    pub(crate) fn new(config: &Config, models: &Path, db: &Path) -> Self {
        Self {
            db: db.to_path_buf(),
            config: config.clone(),
            separator: crate::stems::separator_id(config, models).ok(),
            library: Mutex::new(None),
            sources: Mutex::new(HashMap::new()),
            recent: Mutex::new(VecDeque::new()),
        }
    }

    /// Pins where `ids` take their activity from (`ready`: those with stems now), unless
    /// pinned already: a track keeps what it had when it first joined.
    pub(crate) fn pin(&self, ids: &[TrackId], ready: &std::collections::HashSet<TrackId>) {
        let fresh: Vec<TrackId> = {
            let pinned = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
            ids.iter()
                .copied()
                .filter(|id| !pinned.contains_key(id))
                .collect()
        };
        if fresh.is_empty() {
            return;
        }
        let found = crate::stems::Separation::fill_sources(&self.config, &self.db, &fresh, ready);
        let mut pinned = self.sources.lock().unwrap_or_else(PoisonError::into_inner);
        for (id, s) in found {
            pinned.entry(id).or_insert(s);
        }
        drop(pinned);
        // Nothing read before its sources were pinned is kept.
        self.recent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(t, _)| !fresh.contains(t));
    }

    /// `id`'s analysis filled for the set, with its vocal lines and where they came from.
    pub(crate) fn read(&self, id: TrackId) -> Option<Read> {
        {
            let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(i) = recent.iter().position(|(t, _)| *t == id) {
                let hit = recent.remove(i)?;
                let read = hit.1.clone();
                recent.push_back(hit);
                return Some(read);
            }
        }
        let read = self.read_now(id)?;
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        if recent.len() >= RECENT {
            recent.pop_front();
        }
        recent.push_back((id, read.clone()));
        Some(read)
    }

    fn read_now(&self, id: TrackId) -> Option<Read> {
        let sources = self
            .sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .copied()
            .unwrap_or_default();
        let mut guard = self.library.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.is_none() {
            match Library::open(&self.db) {
                Ok(lib) => *guard = Some(lib),
                Err(e) => {
                    tracing::warn!("reading an analysis: {e}");
                    return None;
                }
            }
        }
        let lib = guard.as_ref()?;
        let mut analysis = match lib.outcome(id) {
            Ok(Some(AnalysisOutcome::Complete(a))) => *a,
            Ok(_) => return None,
            Err(e) => {
                tracing::warn!("reading the analysis of {id}: {e}");
                return None;
            }
        };
        let found = crate::stems::fill_one(
            &self.config,
            self.separator.as_deref(),
            Some(lib),
            id,
            &mut analysis,
            sources,
        );
        drop(guard);
        let (vocal_lines, source) = match found {
            Some((spans, source)) => (Some(Arc::from(spans.as_slice())), Some(source)),
            None => (None, None),
        };
        Some((
            Loaded {
                analysis: Arc::new(analysis),
                vocal_lines,
            },
            source,
        ))
    }
}

impl AnalysisSource for StoredAnalyses {
    fn load(&self, id: TrackId) -> Option<Loaded> {
        self.read(id).map(|(l, _)| l)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::collections::HashMap;
    use std::path::Path;

    use dj_core::stems::{ActivityFrames, SYSTEM_ACTIVITY_SOURCE, Stem};
    use dj_fixtures::{WavFormat, catalog, render, write_fixture};
    use dj_planner::PlanTrack;

    use super::*;
    use crate::library::{Tracks, playable, playable_stored};

    /// Analyses a few fixtures into a library at `db`, and stores Apple's activity for one
    /// of them (vocals in its middle), so its vocals are known.
    fn library(music: &Path, db: &Path, models: &Path, config: &Config) {
        let names = [
            "house_124_am",
            "edm_drop_128",
            "dnb_170",
            "hiphop_85",
            "pop_fade_100",
            "dembow_96",
        ];
        for spec in catalog()
            .iter()
            .filter(|s| names.contains(&s.name.as_str()))
        {
            write_fixture(music, &render(spec), WavFormat::Pcm16).unwrap();
        }
        let decoder = dj_analysis::decode::file_decoder().clone();
        let mut analyzer = dj_analysis::Analyzer::new(config.analysis.clone(), Some(models));
        let key = crate::analyze::cache_key(&analyzer, &decoder).unwrap();
        let mut lib = Library::open(db).unwrap();
        lib.scan(music, &|p: &Path| p.extension().is_some_and(|e| e == "wav"))
            .unwrap();
        lib.enqueue_stale(&key, music).unwrap();
        while let Some(job) = lib.claim_job(1).unwrap() {
            let (a, _) = analyzer
                .analyze_file(&decoder, &job.path, job.track_id)
                .unwrap();
            lib.complete_job(&job, &AnalysisOutcome::Complete(Box::new(a)))
                .unwrap();
        }
        let first = lib.tracks().unwrap()[0].track_id;
        let n = 2_400;
        let sung = |i: usize| if (1_000..1_600).contains(&i) { 255 } else { 0 };
        let frames = ActivityFrames {
            source: SYSTEM_ACTIVITY_SOURCE.to_owned(),
            os_build: "test".to_owned(),
            hop_s: 0.05,
            frames: vec![
                (Stem::Vocals, (0..n).map(sung).collect()),
                (Stem::Drums, vec![255; n]),
            ],
            ranges: vec![(Stem::Vocals, vec![(50.0, 80.0)])],
        };
        lib.store_system_activity(first, &frames).unwrap();
    }

    /// The set `tracks` plan from their first track to the end, compiled, as JSON.
    fn set(tracks: &Tracks, config: &Config) -> String {
        let planner = dj_planner::Planner::new(tracks.plan.clone(), config);
        let plan = planner.plan_set(None, &[]).unwrap();
        let compiled = dj_planner::compile(&planner, &plan, config).unwrap();
        serde_json::to_string(&(plan.order(), &compiled.timeline)).unwrap()
    }

    #[test]
    fn a_set_plans_the_same_with_its_analyses_held_or_stored() {
        let dir = tempfile::tempdir().unwrap();
        let (music, models, db) = (
            dir.path().join("music"),
            dir.path().join("models"),
            dir.path().join("library.sqlite"),
        );
        std::fs::create_dir_all(&music).unwrap();
        std::fs::create_dir_all(&models).unwrap();
        let config = Config::default();
        library(&music, &db, &models, &config);
        let lib = Library::open(&db).unwrap();
        let rows = lib.tracks_under(&music).unwrap();

        // Every analysis held, as offline commands hold them.
        let mut held = playable(
            rows.iter()
                .map(|r| (r.track_id, r.path.clone(), r.outcome.clone().unwrap())),
            &config,
        );
        held.mark_stems(&config, &models, &db, false);
        // Only summaries, as a live set keeps them.
        let source = Arc::new(StoredAnalyses::new(&config, &models, &db));
        let mut stored = playable_stored(
            rows.iter().map(|r| {
                (
                    r.track_id,
                    r.path.clone(),
                    lib.summary(r.track_id).unwrap().unwrap(),
                )
            }),
            &config,
            &source,
        );
        stored.mark_stems(&config, &models, &db, false);
        assert_eq!(held.plan.len(), 6);
        assert!(stored.plan.iter().all(PlanTrack::is_stored));

        let by_id: HashMap<TrackId, &PlanTrack> = stored.plan.iter().map(|t| (t.id, t)).collect();
        let mut sung = 0;
        for h in &held.plan {
            let s = by_id[&h.id];
            assert_eq!(h.summary(), s.summary());
            let (a, b) = (h.load().unwrap(), s.load().unwrap());
            assert_eq!(a.analysis, b.analysis, "filled the same way");
            assert_eq!(a.vocal_lines, b.vocal_lines);
            assert_eq!(
                held.vocals(h.id).map(|v| v.0),
                stored.vocals(h.id).map(|v| v.0)
            );
            sung += usize::from(a.vocal_lines.is_some_and(|l| !l.is_empty()));
        }
        assert_eq!(sung, 1, "Apple's activity filled one song's vocals");
        assert_eq!(set(&held, &config), set(&stored, &config));
    }
}

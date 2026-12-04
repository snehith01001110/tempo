//! The mashup map's entries for a folder (TX-07, ADR 0035): read from the library where they
//! were computed from the same inputs, computed (and stored) where not. Offline commands build
//! it before planning; the live process builds it for the tracks ready at the start, and in
//! the background for each track whose stems arrive mid-set (`JobKind::MashupMap`), handing
//! the entries to the session as a logged command.

use std::collections::HashSet;
use std::path::Path;
use std::time::Instant;

use dj_core::config::Config;
use dj_core::ids::TrackId;
use dj_core::mashup::MashupFit;
use dj_planner::PlanTrack;
use dj_planner::mashup::{MashupSide, fits, inputs_digest};

/// What building the entries did.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MapWork {
    /// Tracks with a current stems layer the map could read.
    pub(crate) sides: usize,
    /// Ordered pairs computed now.
    pub(crate) computed: usize,
    /// Ordered pairs read from the library.
    pub(crate) read: usize,
    /// Wall time, seconds.
    pub(crate) seconds: f64,
}

/// The entries among `tracks` that have stems (`has_stems`), for every ordered pair, or only
/// those involving a track of `new`. `between` is asked before each pair is computed; once it
/// says false, no pair is computed any more and only stored ones are read. Nothing when stems
/// are off or the map is.
pub(crate) fn entries(
    config: &Config,
    models: &Path,
    db: &Path,
    tracks: &[PlanTrack],
    new: Option<&HashSet<TrackId>>,
    mut between: impl FnMut() -> bool,
) -> (Vec<MashupFit>, MapWork) {
    let started = Instant::now();
    let mut work = MapWork::default();
    let cfg = &config.planner.mashup;
    if !cfg.enabled {
        return (Vec::new(), work);
    }
    let Ok(separator) = crate::stems::separator_id(config, models) else {
        return (Vec::new(), work);
    };
    let Ok(mut lib) = dj_library::Library::open(db) else {
        return (Vec::new(), work);
    };
    let mut sides: Vec<(MashupSide, dj_core::stems::StemLayer)> = Vec::new();
    for t in tracks.iter().filter(|t| t.has_stems) {
        let Ok(Some(layer)) = lib.stem_layer(t.id, &separator) else {
            continue;
        };
        if let Some(side) = MashupSide::new(t, &layer, config) {
            sides.push((side, layer));
        }
    }
    sides.sort_by_key(|(s, _)| s.id());
    work.sides = sides.len();
    let mut out = Vec::new();
    let mut computing = true;
    for (v, lv) in &sides {
        for (i, li) in &sides {
            if v.id() == i.id() || new.is_some_and(|n| !n.contains(&v.id()) && !n.contains(&i.id()))
            {
                continue;
            }
            let digest = inputs_digest((v, lv), (i, li), cfg);
            match lib.mashup_pair(v.id(), i.id(), &digest) {
                Ok(Some(stored)) => {
                    work.read += 1;
                    out.extend(stored);
                }
                _ => {
                    computing = computing && between();
                    if !computing {
                        continue;
                    }
                    let f = fits(v, i, cfg);
                    if let Err(e) = lib.store_mashup_pair(v.id(), i.id(), &digest, &f) {
                        tracing::warn!("storing the mashup map: {e}");
                    }
                    work.computed += 1;
                    out.extend(f);
                }
            }
        }
    }
    out.sort_by(|x, y| (x.vocal, x.music, x.vocal_leaves).cmp(&(y.vocal, y.music, y.vocal_leaves)));
    work.seconds = started.elapsed().as_secs_f64();
    (out, work)
}

/// The entries `planner` keeps among `ids` (TX-07): what an audition's planner of those songs
/// needs to plan their pairs as the session's does.
pub(crate) fn kept_among(planner: &dj_planner::Planner, ids: &[TrackId]) -> Vec<MashupFit> {
    planner
        .kept_mashups()
        .into_iter()
        .filter(|f| ids.contains(&f.vocal) && ids.contains(&f.music))
        .collect()
}

/// The live process's map job (TX-07): a background thread that computes the entries of the
/// tracks whose stems arrive mid-set, one heavy job among others (PF-07), each pair after the
/// scheduler's right of way. The control loop never waits for it.
pub(crate) struct Mapper {
    requests: Option<std::sync::mpsc::Sender<Request>>,
    done: std::sync::mpsc::Receiver<Vec<MashupFit>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Request {
    tracks: Vec<PlanTrack>,
    new: HashSet<TrackId>,
}

impl Mapper {
    /// Starts the thread.
    pub(crate) fn start(
        config: &Config,
        models: &Path,
        db: &Path,
        jobs: Option<crate::jobs::Scheduler>,
    ) -> Self {
        use std::sync::atomic::Ordering;
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (cfg, models, db, st) = (
            config.clone(),
            models.to_path_buf(),
            db.to_path_buf(),
            std::sync::Arc::clone(&stop),
        );
        let thread = std::thread::Builder::new()
            .name("dj-mashup-map".into())
            .spawn(move || {
                crate::ffi::enter_background_priority_thread();
                while let Ok(req) = rx.recv() {
                    if st.load(Ordering::Acquire) {
                        return;
                    }
                    let ticket = jobs
                        .as_ref()
                        .map(|j| j.register(crate::jobs::JobKind::MashupMap));
                    let between = || {
                        !st.load(Ordering::Acquire)
                            && ticket.as_ref().is_none_or(|t| t.checkpoint_unless(&st))
                    };
                    let (fits, work) =
                        entries(&cfg, &models, &db, &req.tracks, Some(&req.new), between);
                    drop(ticket);
                    tracing::info!(
                        "mashup map: {} new songs, {} pairs computed in {:.1} s, {} entries",
                        req.new.len(),
                        work.computed,
                        work.seconds,
                        fits.len()
                    );
                    if !fits.is_empty() && done_tx.send(fits).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Self {
            requests: Some(tx),
            done: done_rx,
            stop,
            thread,
        }
    }

    /// Asks for the entries of `new` against every track of `tracks` with stems.
    pub(crate) fn add(&self, tracks: Vec<PlanTrack>, new: HashSet<TrackId>) {
        if let Some(tx) = &self.requests {
            let _ = tx.send(Request { tracks, new });
        }
    }

    /// Entries computed since the last call.
    pub(crate) fn poll(&self) -> Vec<Vec<MashupFit>> {
        self.done.try_iter().collect()
    }
}

impl Drop for Mapper {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        // Closing the queue ends the thread after the pair in hand.
        self.requests = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

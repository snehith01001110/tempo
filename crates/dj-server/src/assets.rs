//! What screens draw a track with (ADR 0028): its waveform, its detail and its artwork, served
//! by the API without going through the control loop. The control loop hands over how to
//! fetch them when a set starts ([`crate::ControlLink::set_assets`]); waveforms and artwork are
//! read on the blocking pool, never on the async thread.

use std::collections::HashMap;
use std::sync::Arc;

use dj_core::ids::TrackId;

/// Fetches a track's bytes (a waveform, artwork), or `None` when there are none.
pub type Fetch = Arc<dyn Fn(TrackId) -> Option<Vec<u8>> + Send + Sync>;

/// How the API serves a set's tracks.
#[derive(Clone, Default)]
pub struct TrackAssets {
    /// The key of the waveforms served (version, points, crossovers): `?v=<key>` is cached
    /// for good.
    pub waveform_key: String,
    /// Reads a track's stored waveform.
    pub waveform: Option<Fetch>,
    /// The key of the stem waveforms served (ST-04).
    pub stem_waveform_key: String,
    /// Reads a track's stored stem waveforms (ST-04).
    pub stem_waveform: Option<Fetch>,
    /// Reads a track's artwork (JPEG or PNG bytes, checked).
    pub art: Option<Fetch>,
    /// Every track's detail, as JSON-ready values.
    pub details: HashMap<TrackId, Arc<crate::detail::TrackDetailView>>,
}

impl std::fmt::Debug for TrackAssets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackAssets")
            .field("waveform_key", &self.waveform_key)
            .field("details", &self.details.len())
            .finish_non_exhaustive()
    }
}

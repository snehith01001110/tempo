//! Clips a transition adds to the two it is made of (EN-02, ADR 0025): a tease of the incoming
//! song before its real entry, one song's stems on a deck of their own, a loop.
//!
//! The compiled timeline keeps one rule the session and the API rely on: its first clips are
//! the play order's, one per track in order (clip `k` plays `order[k]`). A clip a transition
//! adds is appended after them and named in the transition's [`PlacedTransition::clips`] with
//! its role. That is the only way a track may sound outside its own place in the order.

use dj_core::timeline::{Clip, TimelineLimits};
use dj_core::transition::ClipRole;

use crate::PlanError;
use crate::compile::{Compiled, PlacedTransition};

impl Compiled {
    /// Adds `clip` to the `transition`-th transition as `role` (a tease, an acapella or a
    /// loop; not its outgoing or incoming clip): appended to the timeline, which must still
    /// validate with `decks` decks. A tease is of the incoming song and ends before its real
    /// entry; the others are of either song. Returns the clip's index. The master's gain
    /// staging (EN-04) is not redone: the caller stages what it adds.
    pub fn add_clip(
        &mut self,
        transition: usize,
        clip: Clip,
        role: ClipRole,
        decks: u8,
    ) -> Result<usize, PlanError> {
        let bad = PlanError::BadClip;
        let placed = self
            .transitions
            .get(transition)
            .ok_or_else(|| bad(format!("no transition {transition}")))?;
        check_added(placed, &self.timeline.clips, &clip, role).map_err(bad)?;
        let index = self.timeline.clips.len();
        self.timeline.clips.push(clip);
        let limits = TimelineLimits {
            decks,
            ..TimelineLimits::default()
        };
        if let Err(e) = self.timeline.validate(&limits) {
            self.timeline.clips.pop();
            return Err(PlanError::Timeline(e));
        }
        if let Some(t) = self.transitions.get_mut(transition) {
            t.clips.push((index, role));
        }
        Ok(index)
    }

    /// The `transition`-th transition's clips with their roles: outgoing, incoming, then the
    /// ones it added in the order added.
    pub fn transition_clips(&self, transition: usize) -> Vec<(&Clip, ClipRole)> {
        let Some(placed) = self.transitions.get(transition) else {
            return Vec::new();
        };
        let mut out: Vec<(&Clip, ClipRole)> = placed
            .clips
            .iter()
            .filter_map(|&(k, role)| Some((self.timeline.clips.get(k)?, role)))
            .collect();
        out.sort_by_key(|(_, role)| match role {
            ClipRole::Outgoing => 0,
            ClipRole::Incoming => 1,
            _ => 2,
        });
        out
    }

    /// The compiled set's clips against its order (for the session's invariants, EN-02):
    /// clip `k` plays `order[k]` for every track of the order; each transition names its
    /// outgoing and incoming clips; every other clip is named by exactly one transition, in
    /// a role its rules allow. Nothing else repeats a track.
    pub fn check_clips(&self, order: &[dj_core::ids::TrackId]) -> Result<(), String> {
        let clips = &self.timeline.clips;
        if clips.len() < order.len() {
            return Err(format!("{} clips for {} tracks", clips.len(), order.len()));
        }
        for (k, (clip, track)) in clips.iter().zip(order).enumerate() {
            if clip.media.track_id != *track {
                return Err(format!("clip {k} does not play the track in place {k}"));
            }
        }
        let mut claimed = vec![false; clips.len()];
        for (i, placed) in self.transitions.iter().enumerate() {
            let main = |role: ClipRole, k: usize| {
                placed
                    .clips
                    .iter()
                    .filter(|c| c.1 == role)
                    .map(|c| c.0)
                    .eq([k])
            };
            if !main(ClipRole::Outgoing, i) || !main(ClipRole::Incoming, i + 1) {
                return Err(format!(
                    "transition {i} does not name clips {i} and {} as its own",
                    i + 1
                ));
            }
            for &(k, role) in &placed.clips {
                if matches!(role, ClipRole::Outgoing | ClipRole::Incoming) {
                    continue;
                }
                if k < order.len() {
                    return Err(format!("transition {i} adds clip {k} of the play order"));
                }
                let clip = clips
                    .get(k)
                    .ok_or_else(|| format!("transition {i} names clip {k}, which is not there"))?;
                if std::mem::replace(&mut claimed[k], true) {
                    return Err(format!("clip {k} is added by two transitions"));
                }
                let others: Vec<Clip> = clips[..k].to_vec();
                check_added(placed, &others, clip, role)
                    .map_err(|e| format!("transition {i}, clip {k}: {e}"))?;
            }
        }
        if let Some(k) = (order.len()..clips.len()).find(|&k| !claimed[k]) {
            return Err(format!(
                "clip {k} repeats a track outside a declared tease, acapella or loop"
            ));
        }
        Ok(())
    }
}

/// Whether `clip` may be added to `placed` as `role`, against the clips before it.
fn check_added(
    placed: &PlacedTransition,
    clips: &[Clip],
    clip: &Clip,
    role: ClipRole,
) -> Result<(), String> {
    let track = clip.media.track_id;
    match role {
        ClipRole::Outgoing | ClipRole::Incoming => {
            Err("a transition's own clips are compiled, not added".to_owned())
        }
        ClipRole::Tease => {
            if track != placed.to {
                return Err("a tease is of the incoming song".to_owned());
            }
            let entry = placed
                .clips
                .iter()
                .find(|c| c.1 == ClipRole::Incoming)
                .and_then(|c| clips.get(c.0))
                .and_then(|c| c.warp.span())
                .map(|s| s.0)
                .ok_or("the transition has no incoming clip")?;
            match clip.warp.span() {
                Some((_, end)) if end < entry => Ok(()),
                _ => Err("a tease ends before the incoming song's real entry".to_owned()),
            }
        }
        ClipRole::Acapella | ClipRole::Loop => {
            if track == placed.from || track == placed.to {
                Ok(())
            } else {
                Err("an added clip is of one of the transition's two songs".to_owned())
            }
        }
    }
}

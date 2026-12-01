//! Harmonic-mixing costs.

use dj_core::config::KeyMatchConfig;
use dj_core::music::{Key, KeyRelation};

/// Cost of overlapping keys `a` and `b` (already transposed by any pitch shift), scaled by the
/// lower of the two confidences. Unknown keys cost nothing: there is no tonal content to clash.
pub(crate) fn key_cost(a: Option<(Key, f32)>, b: Option<(Key, f32)>, cfg: &KeyMatchConfig) -> f64 {
    let (Some((ka, ca)), Some((kb, cb))) = (a, b) else {
        return 0.0;
    };
    let base = match ka.camelot().relation(kb.camelot()) {
        KeyRelation::Same => cfg.cost_same,
        KeyRelation::Adjacent => cfg.cost_adjacent,
        KeyRelation::Relative => cfg.cost_relative,
        KeyRelation::Clash => cfg.cost_clash,
    };
    base * f64::from(ca.min(cb).clamp(0.0, 1.0))
}

/// A key moved by `semitones`.
pub(crate) fn shifted(key: Option<(Key, f32)>, semitones: i8) -> Option<(Key, f32)> {
    key.map(|(k, c)| (k.transpose(i32::from(semitones)), c))
}

#[cfg(test)]
mod tests {
    use dj_core::music::{Mode, PitchClass};

    use super::*;

    fn k(tonic: i32, mode: Mode) -> Option<(Key, f32)> {
        Some((Key::new(PitchClass::wrapping(tonic), mode), 1.0))
    }

    #[test]
    fn camelot_relations_cost_as_configured() {
        let cfg = KeyMatchConfig::default();
        let am = k(9, Mode::Minor);
        assert_eq!(key_cost(am, am, &cfg), cfg.cost_same);
        assert_eq!(key_cost(am, k(4, Mode::Minor), &cfg), cfg.cost_adjacent); // Em
        assert_eq!(key_cost(am, k(0, Mode::Major), &cfg), cfg.cost_relative); // C
        assert_eq!(key_cost(am, k(10, Mode::Minor), &cfg), cfg.cost_clash); // Bbm
        // A semitone down turns Bbm into Am.
        assert_eq!(
            key_cost(am, shifted(k(10, Mode::Minor), -1), &cfg),
            cfg.cost_same
        );
        assert_eq!(key_cost(am, None, &cfg), 0.0);
    }
}

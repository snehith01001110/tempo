//! What screens draw a track with (ADR 0028): its waveform, as peaks per lane.
//!
//! Until stems exist the lanes are the mixer EQ's three bands (split at its own crossovers, so
//! a lane is exactly what that EQ band controls); with stems they are drums, bass, vocals and
//! the rest. Each point is one byte: `round(255 · sqrt(min(peak, 1)))`, the square root so
//! quiet detail stays visible.

use serde::{Deserialize, Serialize};

/// Version of the waveform computation and its byte layout. Part of every waveform's key.
pub const WAVEFORM_VERSION: u32 = 1;

/// The magic bytes a serialized waveform starts with.
pub const WAVEFORM_MAGIC: &[u8; 4] = b"DJWF";

/// What a lane shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LaneKind {
    /// Below the EQ's low/mid crossover.
    Low,
    /// Between the crossovers.
    Mid,
    /// Above the mid/high crossover.
    High,
    /// The drums stem.
    Drums,
    /// The bass stem.
    Bass,
    /// The vocals stem.
    Vocals,
    /// Everything else.
    Other,
}

impl LaneKind {
    /// Its code in the byte layout.
    pub fn code(self) -> u8 {
        match self {
            LaneKind::Low => 0,
            LaneKind::Mid => 1,
            LaneKind::High => 2,
            LaneKind::Drums => 3,
            LaneKind::Bass => 4,
            LaneKind::Vocals => 5,
            LaneKind::Other => 6,
        }
    }

    /// The kind with this code.
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => LaneKind::Low,
            1 => LaneKind::Mid,
            2 => LaneKind::High,
            3 => LaneKind::Drums,
            4 => LaneKind::Bass,
            5 => LaneKind::Vocals,
            6 => LaneKind::Other,
            _ => return None,
        })
    }
}

/// A track's waveform: one byte per point per lane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waveform {
    /// Sample rate of the audio it was computed from.
    pub sample_rate_hz: u32,
    /// Audio frames per point.
    pub frames_per_point: u32,
    /// The lanes, each with one byte per point (all the same length).
    pub lanes: Vec<(LaneKind, Vec<u8>)>,
}

/// One byte for a peak amplitude (0 to 1 and beyond).
pub fn peak_byte(peak: f32) -> u8 {
    (255.0 * peak.clamp(0.0, 1.0).sqrt()).round() as u8
}

impl Waveform {
    /// Points per lane.
    pub fn points(&self) -> usize {
        self.lanes.first().map_or(0, |l| l.1.len())
    }

    /// The byte layout (little-endian): magic `DJWF`, version `u32`, sample rate `u32`,
    /// frames per point `u32`, points `u32`, lanes `u8`, one kind code `u8` per lane, then each
    /// lane's bytes in turn.
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = self.points();
        let mut out = Vec::with_capacity(21 + self.lanes.len() * (n + 1));
        out.extend_from_slice(WAVEFORM_MAGIC);
        out.extend_from_slice(&WAVEFORM_VERSION.to_le_bytes());
        out.extend_from_slice(&self.sample_rate_hz.to_le_bytes());
        out.extend_from_slice(&self.frames_per_point.to_le_bytes());
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.push(self.lanes.len() as u8);
        out.extend(self.lanes.iter().map(|(k, _)| k.code()));
        for (_, bytes) in &self.lanes {
            out.extend_from_slice(&bytes[..n.min(bytes.len())]);
            out.extend(std::iter::repeat_n(0, n.saturating_sub(bytes.len())));
        }
        out
    }

    /// Reads [`Waveform::to_bytes`]'s layout.
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let u32_at = |i: usize| -> Option<u32> {
            Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
        };
        if b.get(..4)? != WAVEFORM_MAGIC || u32_at(4)? != WAVEFORM_VERSION {
            return None;
        }
        let (sample_rate_hz, frames_per_point, n) = (u32_at(8)?, u32_at(12)?, u32_at(16)? as usize);
        let lanes = *b.get(20)? as usize;
        let kinds = b.get(21..21 + lanes)?;
        let mut at = 21 + lanes;
        let mut out = Vec::with_capacity(lanes);
        for &k in kinds {
            out.push((LaneKind::from_code(k)?, b.get(at..at + n)?.to_vec()));
            at += n;
        }
        Some(Self {
            sample_rate_hz,
            frames_per_point,
            lanes: out,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_round_trip() {
        let w = Waveform {
            sample_rate_hz: 48_000,
            frames_per_point: 256,
            lanes: vec![
                (LaneKind::Low, vec![0, 255, 7]),
                (LaneKind::Mid, vec![1, 2, 3]),
                (LaneKind::High, vec![9, 8, 7]),
            ],
        };
        let b = w.to_bytes();
        assert_eq!(&b[..4], b"DJWF");
        assert_eq!(b.len(), 21 + 3 + 9);
        assert_eq!(Waveform::from_bytes(&b), Some(w));
        assert_eq!(Waveform::from_bytes(&b[..10]), None);
    }

    #[test]
    fn peaks_map_to_bytes_by_square_root() {
        assert_eq!(peak_byte(0.0), 0);
        assert_eq!(peak_byte(1.0), 255);
        assert_eq!(peak_byte(2.0), 255);
        assert_eq!(peak_byte(0.25), 128);
    }
}

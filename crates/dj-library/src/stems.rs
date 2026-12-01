//! Separated stems on disk.
//!
//! Layout: `<root>/<separator>/<track hash>/<stem>.stem`, one file per stem: the magic
//! `DJSTEM01`, sample rate (u32), channels (u32), frames (u64), then planar little-endian `f32`.
//! Files are written to a temporary name and renamed, so a crash never leaves half an entry.

use std::path::{Path, PathBuf};

use dj_core::ids::TrackId;
use dj_core::stems::{Stem, StemAudio, StemStore, StemStoreError};

const MAGIC: &[u8; 8] = b"DJSTEM01";
const HEADER: usize = 8 + 4 + 4 + 8;

/// A [`StemStore`] in a directory.
#[derive(Clone, Debug)]
pub struct FsStemStore {
    root: PathBuf,
}

impl FsStemStore {
    /// A store rooted at `root` (created on first save).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn dir(&self, track: TrackId, separator: &str) -> PathBuf {
        let safe: String = separator
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.root.join(safe).join(track.to_string())
    }
}

fn io(path: &Path, e: std::io::Error) -> StemStoreError {
    StemStoreError::Io(format!("{}: {e}", path.display()))
}

fn encode(sample_rate_hz: u32, channels: &[Vec<f32>]) -> Vec<u8> {
    let frames = channels.first().map_or(0, Vec::len);
    let mut out = Vec::with_capacity(HEADER + 4 * frames * channels.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&sample_rate_hz.to_le_bytes());
    out.extend_from_slice(&(channels.len() as u32).to_le_bytes());
    out.extend_from_slice(&(frames as u64).to_le_bytes());
    for ch in channels {
        for v in ch.iter().take(frames) {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

fn decode(path: &Path, bytes: &[u8]) -> Result<(u32, Vec<Vec<f32>>), StemStoreError> {
    let bad = |why: &str| StemStoreError::Corrupt(format!("{}: {why}", path.display()));
    if bytes.len() < HEADER || &bytes[..8] != MAGIC {
        return Err(bad("not a stem file"));
    }
    let u32_at =
        |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    let rate = u32_at(8);
    let channels = u32_at(12) as usize;
    let mut f = [0u8; 8];
    f.copy_from_slice(&bytes[16..24]);
    let frames = u64::from_le_bytes(f) as usize;
    if bytes.len() != HEADER + 4 * frames * channels || channels == 0 {
        return Err(bad("length does not match its header"));
    }
    let data = &bytes[HEADER..];
    let out = (0..channels)
        .map(|c| {
            data[4 * c * frames..4 * (c + 1) * frames]
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect()
        })
        .collect();
    Ok((rate, out))
}

impl StemStore for FsStemStore {
    fn load(&self, track: TrackId, separator: &str) -> Result<Option<StemAudio>, StemStoreError> {
        let dir = self.dir(track, separator);
        if !dir.is_dir() {
            return Ok(None);
        }
        let mut stems = Vec::new();
        let mut rate = None;
        for stem in Stem::ALL {
            let path = dir.join(format!("{}.stem", stem.name()));
            if !path.exists() {
                continue;
            }
            let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
            let (r, channels) = decode(&path, &bytes)?;
            if rate.is_some_and(|x| x != r) {
                return Err(StemStoreError::Corrupt(format!(
                    "{}: sample rates differ",
                    dir.display()
                )));
            }
            rate = Some(r);
            stems.push((stem, channels));
        }
        Ok(rate.map(|sample_rate_hz| StemAudio {
            sample_rate_hz,
            stems,
        }))
    }

    fn save(
        &self,
        track: TrackId,
        separator: &str,
        stems: &StemAudio,
    ) -> Result<(), StemStoreError> {
        let dir = self.dir(track, separator);
        std::fs::create_dir_all(&dir).map_err(|e| io(&dir, e))?;
        for (stem, channels) in &stems.stems {
            let path = dir.join(format!("{}.stem", stem.name()));
            let tmp = path.with_extension("stem.tmp");
            std::fs::write(&tmp, encode(stems.sample_rate_hz, channels))
                .map_err(|e| io(&tmp, e))?;
            std::fs::rename(&tmp, &path).map_err(|e| io(&path, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use dj_core::ids::Digest;

    use super::*;

    #[test]
    fn stems_round_trip_and_corruption_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsStemStore::new(tmp.path());
        let track = TrackId(Digest::of_bytes(b"track"));
        assert!(store.load(track, "sep:1").unwrap().is_none());
        let audio = StemAudio {
            sample_rate_hz: 44_100,
            stems: vec![
                (
                    Stem::Drums,
                    vec![vec![0.1, -0.2, 0.3], vec![0.0, 0.5, -0.5]],
                ),
                (
                    Stem::Vocals,
                    vec![vec![1.0, 0.0, -1.0], vec![0.25, 0.25, 0.25]],
                ),
            ],
        };
        store.save(track, "sep:1", &audio).unwrap();
        assert_eq!(store.load(track, "sep:1").unwrap().unwrap(), audio);
        assert!(store.load(track, "sep:2").unwrap().is_none());
        let file = store.dir(track, "sep:1").join("vocals.stem");
        let mut bytes = std::fs::read(&file).unwrap();
        bytes.truncate(bytes.len() - 4);
        std::fs::write(&file, bytes).unwrap();
        assert!(matches!(
            store.load(track, "sep:1"),
            Err(StemStoreError::Corrupt(_))
        ));
    }
}

//! Recognising protected (DRM) files from their own bytes, so they are refused before any
//! decoder sees them (ADR 0039). FairPlay files from the iTunes Store (`.m4p`, or `.m4a` with a
//! `drms` sample entry) and encrypted MP4 audio (`enca`) cannot be played and are never decoded.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use dj_core::decode::DecodeError;

/// Extensions that always mean a protected file.
const PROTECTED_EXTENSIONS: &[&str] = &["m4p"];

/// Sample-entry types of protected audio: Apple FairPlay, and Common Encryption.
const PROTECTED_ENTRIES: &[&[u8; 4]] = &[b"drms", b"enca"];

/// Largest `moov` box read (the track tables of a very long file are a few megabytes).
const MAX_MOOV_BYTES: u64 = 256 << 20;

/// Containers on the way from `moov` to the sample descriptions.
const PATH: &[&[u8; 4]] = &[b"trak", b"mdia", b"minf", b"stbl", b"stsd"];

/// Whether `path` is a protected file: by its extension, or, for an MP4 file, by the type of
/// its audio sample descriptions. A file that is not MP4 is not protected by this test.
pub fn is_protected(path: &Path) -> Result<bool, DecodeError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if PROTECTED_EXTENSIONS.contains(&ext.as_str()) {
        return Ok(true);
    }
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let Some(moov) = find_moov(&mut file, len)? else {
        return Ok(false);
    };
    Ok(protected_in(&moov, 0))
}

/// Reads a box header at the reader's position: (header length, body length, type).
fn header(file: &mut File, at: u64, len: u64) -> std::io::Result<Option<(u64, u64, [u8; 4])>> {
    if at + 8 > len {
        return Ok(None);
    }
    let mut h = [0u8; 8];
    file.read_exact(&mut h)?;
    let size = u64::from(u32::from_be_bytes([h[0], h[1], h[2], h[3]]));
    let kind = [h[4], h[5], h[6], h[7]];
    let (head, size) = match size {
        0 => (8, len - at),
        1 => {
            let mut big = [0u8; 8];
            if at + 16 > len {
                return Ok(None);
            }
            file.read_exact(&mut big)?;
            (16, u64::from_be_bytes(big))
        }
        n => (8, n),
    };
    if size < head || at + size > len {
        return Ok(None);
    }
    Ok(Some((head, size - head, kind)))
}

/// The body of the top-level `moov` box, if the file is MP4 (it starts with `ftyp`).
fn find_moov(file: &mut File, len: u64) -> Result<Option<Vec<u8>>, DecodeError> {
    let mut at = 0u64;
    let mut first = true;
    loop {
        file.seek(SeekFrom::Start(at))?;
        let Some((head, body, kind)) = header(file, at, len)? else {
            return Ok(None);
        };
        if first && &kind != b"ftyp" {
            return Ok(None);
        }
        first = false;
        if &kind == b"moov" {
            if body > MAX_MOOV_BYTES {
                return Err(DecodeError::Unsupported(format!(
                    "an MP4 index of {body} bytes"
                )));
            }
            let mut moov = vec![0u8; body as usize];
            file.read_exact(&mut moov)?;
            return Ok(Some(moov));
        }
        at += head + body;
    }
}

/// Child boxes of `body`: (type, body).
fn children(mut body: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let h = body.get(..8)?;
        let size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
        let kind = [h[4], h[5], h[6], h[7]];
        let (head, size) = match size {
            0 => (8, body.len()),
            1 => {
                let b = body.get(8..16)?;
                let big = u64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                (16, usize::try_from(big).ok()?)
            }
            n => (8, n),
        };
        if size < head || size > body.len() {
            return None;
        }
        let inner = body.get(head..size)?;
        body = body.get(size..)?;
        Some((kind, inner))
    })
}

/// Whether any track under `body` (at depth `depth` of [`PATH`]) has a protected sample entry.
fn protected_in(body: &[u8], depth: usize) -> bool {
    let Some(want) = PATH.get(depth) else {
        // `stsd`: version and flags, an entry count, then one box per sample description.
        return body.get(8..).is_some_and(|entries| {
            children(entries).any(|(k, _)| PROTECTED_ENTRIES.contains(&&k))
        });
    };
    children(body)
        .filter(|(k, _)| k == *want)
        .any(|(_, inner)| protected_in(inner, depth + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn mp4(entry: &[u8; 4]) -> Vec<u8> {
        let mut stsd = vec![0, 0, 0, 0, 0, 0, 0, 1];
        stsd.extend(boxed(entry, &[0; 28]));
        let mut inner = boxed(b"stsd", &stsd);
        for kind in [b"stbl", b"minf", b"mdia", b"trak", b"moov"] {
            inner = boxed(kind, &inner);
        }
        let mut file = boxed(b"ftyp", b"M4A \0\0\0\0");
        file.extend(boxed(b"free", &[0; 16]));
        file.extend(inner);
        file
    }

    fn check(bytes: &[u8], name: &str) -> bool {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(name);
        std::fs::write(&p, bytes).unwrap();
        is_protected(&p).unwrap()
    }

    #[test]
    fn sample_entries_decide() {
        assert!(!check(&mp4(b"mp4a"), "a.m4a"));
        assert!(!check(&mp4(b"alac"), "a.m4a"));
        assert!(check(&mp4(b"drms"), "a.m4a"));
        assert!(check(&mp4(b"enca"), "a.mp4"));
        // The extension alone is enough.
        assert!(check(&mp4(b"mp4a"), "a.m4p"));
        // Not MP4: not judged here.
        assert!(!check(b"ID3\x04\0\0\0\0\0\0 not mp4 at all", "a.mp3"));
        assert!(!check(&[], "a.m4a"));
    }

    #[test]
    fn damaged_boxes_do_not_panic() {
        let mut bytes = mp4(b"drms");
        bytes.truncate(bytes.len() - 20);
        assert!(!check(&bytes, "a.m4a"));
        let mut bytes = mp4(b"mp4a");
        bytes[3] = 0xff; // ftyp claims more than the file holds
        assert!(!check(&bytes, "a.m4a"));
    }
}

//! Apple's Music Understanding framework (macOS 27 and later) through the Swift bridge in
//! `swift/music_understanding.swift` (ST-06): which of vocals, drums, bass and other play
//! when, as the framework reports it. Built with the `system-analysis` feature where the SDK
//! has the framework (`cfg(dj_music_understanding)`, set by the build script); checked at run
//! time, since the framework is weakly linked. Elsewhere every call says why it is absent.

use std::path::Path;

use dj_core::stems::{ActivityFrames, SYSTEM_ACTIVITY_SOURCE, Stem};

/// Why the framework gave no activity.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SystemAnalysisError {
    /// This binary was built without the bridge (no feature, or an SDK without the framework).
    #[cfg_attr(dj_music_understanding, allow(dead_code))]
    NotBuilt,
    /// The framework is not on this Mac (macOS before 27).
    #[cfg_attr(not(dj_music_understanding), allow(dead_code))]
    Absent(String),
    /// The framework refused or failed on the file.
    #[cfg_attr(not(dj_music_understanding), allow(dead_code))]
    Failed(String),
}

impl std::fmt::Display for SystemAnalysisError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotBuilt => write!(f, "not in this build"),
            Self::Absent(why) => write!(f, "not on this Mac: {why}"),
            Self::Failed(why) => write!(f, "failed: {why}"),
        }
    }
}

#[cfg(dj_music_understanding)]
mod bridge {
    use std::ffi::c_char;

    unsafe extern "C" {
        pub(super) fn dj_mu_available() -> i32;
        pub(super) fn dj_mu_instrument_activity(path: *const c_char) -> *mut c_char;
        pub(super) fn dj_mu_free(json: *mut c_char);
    }
}

/// Whether this binary has the bridge and the framework is on this Mac.
pub(crate) fn available() -> bool {
    #[cfg(dj_music_understanding)]
    {
        // SAFETY: takes no arguments and touches no memory of ours; it only asks the OS
        // version.
        unsafe { bridge::dj_mu_available() == 1 }
    }
    #[cfg(not(dj_music_understanding))]
    {
        false
    }
}

/// The instrument activity of the audio file at `path`, as the framework reports it. Blocks
/// until the framework is done (about 1 to 4 s for a song on the development Mac).
pub(crate) fn instrument_activity(path: &Path) -> Result<ActivityFrames, SystemAnalysisError> {
    #[cfg(dj_music_understanding)]
    {
        use std::ffi::{CStr, CString};
        let c_path = CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| SystemAnalysisError::Failed("a path with a NUL byte".to_owned()))?;
        // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call; the bridge
        // only reads it.
        let raw = unsafe { bridge::dj_mu_instrument_activity(c_path.as_ptr()) };
        if raw.is_null() {
            return Err(SystemAnalysisError::Failed("no answer".to_owned()));
        }
        // SAFETY: `raw` is the non-null, NUL-terminated string the bridge made with strdup;
        // it stays valid until `dj_mu_free`, called once just below after copying it.
        let json = unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `raw` came from the bridge's strdup and is freed exactly once, here.
        unsafe { bridge::dj_mu_free(raw) };
        parse(&json)
    }
    #[cfg(not(dj_music_understanding))]
    {
        let _ = path;
        Err(SystemAnalysisError::NotBuilt)
    }
}

/// Reads the bridge's JSON answer into frames on a regular hop.
#[cfg_attr(not(dj_music_understanding), allow(dead_code))]
fn parse(json: &str) -> Result<ActivityFrames, SystemAnalysisError> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| SystemAnalysisError::Failed(format!("unreadable answer: {e}")))?;
    if let Some(why) = v.get("absent").and_then(|w| w.as_str()) {
        return Err(SystemAnalysisError::Absent(why.to_owned()));
    }
    if let Some(why) = v.get("error").and_then(|w| w.as_str()) {
        return Err(SystemAnalysisError::Failed(why.to_owned()));
    }
    let stem_of = |name: &str| match name {
        "vocal" => Some(Stem::Vocals),
        "drum" => Some(Stem::Drums),
        "bass" => Some(Stem::Bass),
        "other" => Some(Stem::Other),
        _ => None,
    };
    let pairs = |x: &serde_json::Value| -> Vec<(f64, f64)> {
        x.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|p| Some((p.get(0)?.as_f64()?, p.get(1)?.as_f64()?)))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut timed: Vec<(Stem, Vec<(f64, f64)>)> = Vec::new();
    if let Some(obj) = v.get("activity").and_then(|a| a.as_object()) {
        for (name, values) in obj {
            if let Some(stem) = stem_of(name) {
                timed.push((stem, pairs(values)));
            }
        }
    }
    // The hop: the median step between frames (the framework reports every 50 ms).
    let mut steps: Vec<f64> = timed
        .iter()
        .flat_map(|(_, p)| p.windows(2).map(|w| w[1].0 - w[0].0))
        .filter(|d| *d > 0.0)
        .collect();
    steps.sort_by(f64::total_cmp);
    let hop_s = steps.get(steps.len() / 2).copied().unwrap_or(0.05);
    let mut frames: Vec<(Stem, Vec<u8>)> = timed
        .into_iter()
        .map(|(stem, p)| {
            let len = p
                .iter()
                .map(|(t, _)| (t / hop_s).round().max(0.0) as usize + 1)
                .max()
                .unwrap_or(0);
            let mut out = vec![0u8; len];
            for (t, value) in p {
                let i = (t / hop_s).round().max(0.0) as usize;
                if let Some(slot) = out.get_mut(i) {
                    *slot = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
            (stem, out)
        })
        .collect();
    frames.sort_by_key(|(s, _)| Stem::ALL.iter().position(|x| x == s));
    let mut ranges: Vec<(Stem, Vec<(f64, f64)>)> = v
        .get("ranges")
        .and_then(|r| r.as_object())
        .map(|obj| {
            obj.iter()
                .filter_map(|(name, spans)| Some((stem_of(name)?, pairs(spans))))
                .collect()
        })
        .unwrap_or_default();
    ranges.sort_by_key(|(s, _)| Stem::ALL.iter().position(|x| x == s));
    Ok(ActivityFrames {
        source: SYSTEM_ACTIVITY_SOURCE.to_owned(),
        os_build: v
            .get("os_build")
            .and_then(|b| b.as_str())
            .unwrap_or("unknown")
            .to_owned(),
        hop_s,
        frames,
        ranges,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_is_read_onto_a_regular_hop() {
        let json = r#"{"os_build":"26A434",
            "activity":{"bass":[[0.0,0.0],[0.05,0.5]],"vocal":[[0.0,1.0],[0.05,0.25],[0.1,0.0]],
                        "piano":[[0.0,1.0]]},
            "ranges":{"vocal":[[0.0,0.07]]}}"#;
        let f = parse(json).unwrap();
        assert_eq!(f.source, SYSTEM_ACTIVITY_SOURCE);
        assert_eq!(f.os_build, "26A434");
        assert!((f.hop_s - 0.05).abs() < 1e-9);
        assert_eq!(f.frames(Stem::Vocals), Some(&[255u8, 64, 0][..]));
        assert_eq!(f.frames(Stem::Bass), Some(&[0u8, 128][..]));
        assert_eq!(f.frames(Stem::Drums), None);
        assert_eq!(
            f.frames.len(),
            2,
            "an instrument we do not know is left out"
        );
        assert_eq!(f.frames[0].0, Stem::Bass, "in the stems' fixed order");
        assert_eq!(f.ranges(Stem::Vocals), Some(&[(0.0, 0.07)][..]));
    }

    #[test]
    fn absent_and_failed_answers_say_why() {
        assert_eq!(
            parse(r#"{"absent":"macOS 27 or later is needed"}"#),
            Err(SystemAnalysisError::Absent(
                "macOS 27 or later is needed".to_owned()
            ))
        );
        assert!(matches!(
            parse(r#"{"error":"invalidAsset"}"#),
            Err(SystemAnalysisError::Failed(_))
        ));
    }

    /// On a Mac with the framework, a fixture gives frames for the four stems; elsewhere the
    /// call says why it is absent and nothing fails.
    #[test]
    fn a_fixture_is_analysed_where_the_framework_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44_100 * 4 {
            let t = f64::from(i) / 44_100.0;
            let kick = if (t * 2.0).fract() < 0.05 { 0.6 } else { 0.0 };
            let s = ((t * 110.0 * std::f64::consts::TAU).sin() * 0.3 + kick) * 20_000.0;
            w.write_sample(s as i16).unwrap();
            w.write_sample(s as i16).unwrap();
        }
        w.finalize().unwrap();
        match instrument_activity(&path) {
            Ok(f) => {
                assert!(available());
                assert_eq!(f.frames.len(), 4, "{:?}", f.frames.iter().map(|x| x.0));
                assert!(f.frames.iter().all(|(_, v)| v.len() >= 70), "4 s at 50 ms");
                assert!((f.hop_s - 0.05).abs() < 0.01, "hop {}", f.hop_s);
            }
            Err(SystemAnalysisError::NotBuilt) => assert!(!available()),
            Err(SystemAnalysisError::Absent(_)) => assert!(!available()),
            Err(e) => panic!("{e}"),
        }
    }
}

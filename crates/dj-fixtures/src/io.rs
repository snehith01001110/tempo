//! Writing fixtures to disk.

use std::path::{Path, PathBuf};

use crate::render::Rendered;
use crate::synth::Rng;

/// Sample format of written WAV files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    /// 32-bit float: bit-exact with the rendered buffer.
    Float32,
    /// 16-bit PCM with TPDF dither, like a typical released file.
    Pcm16,
}

/// Why writing a fixture failed.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// WAV encoding failed.
    #[error("writing WAV {path}: {source}")]
    Wav {
        /// Destination.
        path: PathBuf,
        /// Cause.
        source: hound::Error,
    },
    /// Writing the ground truth failed.
    #[error("writing ground truth {path}: {source}")]
    Truth {
        /// Destination.
        path: PathBuf,
        /// Cause.
        source: std::io::Error,
    },
    /// Serializing the ground truth failed.
    #[error("serializing ground truth: {0}")]
    Json(#[from] serde_json::Error),
}

/// Writes `<dir>/<name>.wav` and `<dir>/<name>.truth.json`. Returns the WAV path.
pub fn write_fixture(
    dir: &Path,
    rendered: &Rendered,
    format: WavFormat,
) -> Result<PathBuf, WriteError> {
    let name = &rendered.truth.name;
    let wav_path = dir.join(format!("{name}.wav"));
    write_wav(&wav_path, rendered, format)?;
    let truth_path = dir.join(format!("{name}.truth.json"));
    let mut json = serde_json::to_string_pretty(&rendered.truth)?;
    json.push('\n');
    std::fs::write(&truth_path, json).map_err(|source| WriteError::Truth {
        path: truth_path,
        source,
    })?;
    Ok(wav_path)
}

/// Writes the exact stems of a fixture as 32-bit float WAVs, `<dir>/<stem>.wav`, creating
/// `dir`.
pub fn write_stems(dir: &Path, rendered: &Rendered) -> Result<(), WriteError> {
    std::fs::create_dir_all(dir).map_err(|source| WriteError::Truth {
        path: dir.to_owned(),
        source,
    })?;
    for (stem, channels) in &rendered.stems.stems {
        let path = dir.join(format!("{}.wav", stem.name()));
        let wav_err = |source| WriteError::Wav {
            path: path.clone(),
            source,
        };
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: rendered.stems.sample_rate_hz,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).map_err(wav_err)?;
        let (l, r) = (&channels[0], &channels[1]);
        for (a, b) in l.iter().zip(r) {
            w.write_sample(*a).map_err(wav_err)?;
            w.write_sample(*b).map_err(wav_err)?;
        }
        w.finalize().map_err(wav_err)?;
    }
    Ok(())
}

fn write_wav(path: &Path, rendered: &Rendered, format: WavFormat) -> Result<(), WriteError> {
    let wav_err = |source| WriteError::Wav {
        path: path.to_owned(),
        source,
    };
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rendered.truth.sample_rate_hz,
        bits_per_sample: match format {
            WavFormat::Float32 => 32,
            WavFormat::Pcm16 => 16,
        },
        sample_format: match format {
            WavFormat::Float32 => hound::SampleFormat::Float,
            WavFormat::Pcm16 => hound::SampleFormat::Int,
        },
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(wav_err)?;
    let mut dither = Rng::new(rendered.truth.spec.seed ^ 0xD1);
    for (&l, &r) in rendered.left.iter().zip(&rendered.right) {
        for s in [l, r] {
            match format {
                WavFormat::Float32 => writer.write_sample(s).map_err(wav_err)?,
                WavFormat::Pcm16 => {
                    // Triangular dither of ±1 LSB.
                    let d = 0.5 * (dither.bipolar() + dither.bipolar());
                    let v = (s * 32_767.0 + d).round().clamp(-32_768.0, 32_767.0);
                    writer.write_sample(v as i16).map_err(wav_err)?;
                }
            }
        }
    }
    writer.finalize().map_err(wav_err)
}

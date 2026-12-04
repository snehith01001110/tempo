//! Audio engine parameters. Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};

/// Rendering, gain staging and fail-safe parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    /// Output sample rate. Tracks are resampled to it when loaded.
    pub sample_rate_hz: u32,
    /// Frames per render block.
    pub block_frames: u32,
    /// How far ahead of the audio callback the render thread runs, in milliseconds.
    pub lookahead_ms: f64,
    /// Number of deck slots.
    pub decks: u8,
    /// Isolator EQ crossovers.
    pub eq: EqConfig,
    /// Filter range.
    pub filter: FilterConfig,
    /// Loudness normalization and master limiter.
    pub gain: GainConfig,
    /// Time-stretcher integration.
    pub stretch: StretchConfig,
    /// Echo (delay) effect.
    pub echo: EchoConfig,
    /// Output device and fail-safes.
    pub output: OutputConfig,
    /// How much decoded audio the live process keeps in memory (PF-04).
    pub memory: MemoryConfig,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate_hz: 48_000,
            block_frames: 128,
            lookahead_ms: 200.0,
            decks: 4,
            eq: EqConfig::default(),
            filter: FilterConfig::default(),
            gain: GainConfig::default(),
            stretch: StretchConfig::default(),
            echo: EchoConfig::default(),
            output: OutputConfig::default(),
            memory: MemoryConfig::default(),
        }
    }
}

impl EngineConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        ensure(
            (22_050..=192_000).contains(&self.sample_rate_hz),
            "engine.sample_rate_hz",
            "must be within 22050..=192000",
        )?;
        ensure(
            self.block_frames.is_power_of_two() && (16..=4096).contains(&self.block_frames),
            "engine.block_frames",
            "must be a power of two within 16..=4096",
        )?;
        in_range(self.lookahead_ms, 10.0, 2_000.0, "engine.lookahead_ms")?;
        ensure(
            (2..=8).contains(&self.decks),
            "engine.decks",
            "must be within 2..=8",
        )?;
        let nyquist = f64::from(self.sample_rate_hz) / 2.0;
        ensure(
            self.eq.low_mid_hz > 20.0 && self.eq.low_mid_hz < self.eq.mid_high_hz,
            "engine.eq.low_mid_hz",
            "must be above 20 Hz and below mid_high_hz",
        )?;
        ensure(
            self.eq.mid_high_hz < nyquist,
            "engine.eq.mid_high_hz",
            "must be below Nyquist",
        )?;
        ensure(
            self.filter.min_cutoff_hz > 0.0
                && self.filter.min_cutoff_hz < self.filter.max_cutoff_hz
                && self.filter.max_cutoff_hz < nyquist,
            "engine.filter.min_cutoff_hz",
            "need 0 < min_cutoff_hz < max_cutoff_hz < Nyquist",
        )?;
        in_range(
            self.gain.target_loudness_lufs,
            -40.0,
            0.0,
            "engine.gain.target_loudness_lufs",
        )?;
        in_range(
            self.gain.max_track_gain_db,
            0.0,
            40.0,
            "engine.gain.max_track_gain_db",
        )?;
        in_range(
            self.gain.limiter_ceiling_dbtp,
            -20.0,
            0.0,
            "engine.gain.limiter_ceiling_dbtp",
        )?;
        in_range(
            self.gain.limiter_lookahead_ms,
            0.5,
            50.0,
            "engine.gain.limiter_lookahead_ms",
        )?;
        in_range(
            self.gain.param_slew_ms,
            0.5,
            100.0,
            "engine.gain.param_slew_ms",
        )?;
        in_range(
            self.stretch.bypass_crossfade_ms,
            1.0,
            200.0,
            "engine.stretch.bypass_crossfade_ms",
        )?;
        in_range(
            self.stretch.max_drift_ms,
            0.01,
            10.0,
            "engine.stretch.max_drift_ms",
        )?;
        in_range(
            self.stretch.jump_crossfade_ms,
            1.0,
            10.0,
            "engine.stretch.jump_crossfade_ms",
        )?;
        in_range(self.echo.max_delay_s, 0.1, 16.0, "engine.echo.max_delay_s")?;
        ensure(
            self.memory.mixes_mb >= 100,
            "engine.memory.mixes_mb",
            "must be at least 100",
        )?;
        ensure(
            self.echo.tail_highpass_hz > 0.0
                && self.echo.tail_highpass_hz < self.echo.tail_lowpass_hz
                && self.echo.tail_lowpass_hz < nyquist,
            "engine.echo.tail_highpass_hz",
            "need 0 < tail_highpass_hz < tail_lowpass_hz < Nyquist",
        )?;
        in_range(
            self.output.underrun_fade_ms,
            0.5,
            50.0,
            "engine.output.underrun_fade_ms",
        )?;
        in_range(
            self.output.dead_air_threshold_dbfs,
            -120.0,
            0.0,
            "engine.output.dead_air_threshold_dbfs",
        )?;
        in_range(
            self.output.dead_air_max_s,
            0.1,
            30.0,
            "engine.output.dead_air_max_s",
        )?;
        ensure(
            self.output.persist_interval_ms >= 100,
            "engine.output.persist_interval_ms",
            "must be at least 100",
        )?;
        ensure(
            self.output.reopen_retry_ms >= 10
                && self.output.reopen_retry_max_ms >= self.output.reopen_retry_ms,
            "engine.output.reopen_retry_max_ms",
            "reopen_retry_ms must be at least 10 and reopen_retry_max_ms at least reopen_retry_ms",
        )?;
        ensure(
            (32..=4096).contains(&self.output.device_buffer_frames),
            "engine.output.device_buffer_frames",
            "must be within 32..=4096",
        )?;
        Ok(())
    }
}

/// Three-band isolator EQ built from Linkwitz-Riley 4th-order crossovers. Each band goes from
/// full kill to unity; at unity the bands sum flat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EqConfig {
    /// Crossover between the low and mid bands, in Hz.
    pub low_mid_hz: f64,
    /// Crossover between the mid and high bands, in Hz.
    pub mid_high_hz: f64,
}

impl Default for EqConfig {
    fn default() -> Self {
        Self {
            low_mid_hz: 250.0,
            mid_high_hz: 4_000.0,
        }
    }
}

/// State-variable HPF/LPF range. Automation lanes give cutoffs in Hz; these bound them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct FilterConfig {
    /// Lowest cutoff; a high-pass at this cutoff counts as bypassed, in Hz.
    pub min_cutoff_hz: f64,
    /// Highest cutoff; a low-pass at this cutoff counts as bypassed, in Hz.
    pub max_cutoff_hz: f64,
}

impl Default for FilterConfig {
    fn default() -> Self {
        Self {
            min_cutoff_hz: 20.0,
            max_cutoff_hz: 20_000.0,
        }
    }
}

/// Loudness normalization and the master limiter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GainConfig {
    /// Each track is gained to this integrated loudness, in LUFS.
    pub target_loudness_lufs: f64,
    /// Largest boost applied to a quiet track, in dB.
    pub max_track_gain_db: f64,
    /// Master true-peak ceiling, in dBTP.
    pub limiter_ceiling_dbtp: f64,
    /// Limiter look-ahead, in milliseconds.
    pub limiter_lookahead_ms: f64,
    /// Limiter release time, in milliseconds.
    pub limiter_release_ms: f64,
    /// Every automated parameter is slew-limited to reach a new value no faster than this, in
    /// milliseconds, so no change can click.
    pub param_slew_ms: f64,
}

impl Default for GainConfig {
    fn default() -> Self {
        Self {
            target_loudness_lufs: -14.0,
            max_track_gain_db: 12.0,
            limiter_ceiling_dbtp: -1.0,
            limiter_lookahead_ms: 5.0,
            limiter_release_ms: 100.0,
            param_slew_ms: 5.0,
        }
    }
}

/// Time-stretcher integration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StretchConfig {
    /// Crossfade between the stretched and bypass paths, in milliseconds.
    pub bypass_crossfade_ms: f64,
    /// The warp-map follower corrects the stretcher's input position every block. A
    /// correction larger than this (a source jump in the timeline) re-seeks the stretcher
    /// instead, in milliseconds.
    pub max_drift_ms: f64,
    /// A jump inside a clip (a loop's wrap, a roll; ADR 0025) is played as one continuous
    /// signal: the old source position fades out while the new one fades in, equal-power,
    /// over this long, ending on the jump so the beat jumped to lands whole. In milliseconds of
    /// source; at most 10, which the timeline's spacing between jumps leaves room for.
    pub jump_crossfade_ms: f64,
}

impl Default for StretchConfig {
    fn default() -> Self {
        Self {
            bypass_crossfade_ms: 20.0,
            max_drift_ms: 1.0,
            jump_crossfade_ms: 8.0,
        }
    }
}

/// Tempo-synced echo. Delay times come from the timeline; the feedback path is band-limited
/// so repeats get darker and thinner, the way a DJ echo-out tails away instead of building
/// up mud or harshness.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EchoConfig {
    /// Longest delay the buffer holds; longer lane values are clamped, in seconds.
    pub max_delay_s: f64,
    /// High-pass in the feedback path, in Hz.
    pub tail_highpass_hz: f64,
    /// Low-pass in the feedback path, in Hz.
    pub tail_lowpass_hz: f64,
}

impl Default for EchoConfig {
    fn default() -> Self {
        Self {
            max_delay_s: 8.0,
            tail_highpass_hz: 300.0,
            tail_lowpass_hz: 6_000.0,
        }
    }
}

/// Output device handling and fail-safes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// On ring underrun the callback fades to silence over this many milliseconds.
    pub underrun_fade_ms: f64,
    /// Output below this level counts as silence for the dead-air guard, in dBFS.
    pub dead_air_threshold_dbfs: f64,
    /// Silence lasting this long during playback forces the next track, in seconds.
    pub dead_air_max_s: f64,
    /// Session state is persisted this often, in milliseconds.
    pub persist_interval_ms: u32,
    /// After device loss, the first reopen is retried after this many milliseconds; each
    /// further failure doubles the wait up to `reopen_retry_max_ms` (ADR 0044). A change of the
    /// system's output device retries at once.
    pub reopen_retry_ms: u32,
    /// Longest wait between reopen attempts while the device keeps failing, in milliseconds.
    pub reopen_retry_max_ms: u32,
    /// Frames per device callback, asked of the output device instead of taking its default
    /// (PF-05, ADR 0038); clamped to what the device allows. The render ring
    /// (`engine.lookahead_ms`) is what absorbs a late render thread; this sets how often the
    /// device takes from it.
    pub device_buffer_frames: u32,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            underrun_fade_ms: 3.0,
            dead_air_threshold_dbfs: -50.0,
            dead_air_max_s: 2.0,
            persist_interval_ms: 1_000,
            reopen_retry_ms: 500,
            reopen_retry_max_ms: 8_000,
            device_buffer_frames: 512,
        }
    }
}

/// Byte budgets for the decoded audio the live process holds (PF-04, ADR 0037). A four-minute
/// track at 48 kHz takes 92 MB as the engine holds it (stereo 32-bit float).
///
/// Audio is never dropped to stay inside a budget. When the songs the plan needs would not fit
/// (very long tracks), the set plans one song past the one coming in instead of two, so a song
/// fewer is held; the status reports it (`metrics.plan_ahead`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryConfig {
    /// Decoded mixes (whole tracks at the engine rate), MB. 600 holds six four-minute tracks;
    /// a set needs three or four at a time.
    pub mixes_mb: u32,
    /// Decoded stems, MB (ST-05 plays them inside it).
    pub stems_mb: u32,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            mixes_mb: 600,
            stems_mb: 500,
        }
    }
}

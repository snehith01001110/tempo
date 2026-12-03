use super::*;

#[test]
fn defaults_validate() {
    Config::default().validate().unwrap();
}

#[test]
fn empty_file_means_defaults() {
    assert_eq!(Config::from_toml_str("").unwrap(), Config::default());
}

#[test]
fn toml_round_trip() {
    let text = Config::default().to_toml_string().unwrap();
    assert_eq!(Config::from_toml_str(&text).unwrap(), Config::default());
}

#[test]
fn partial_override_keeps_other_defaults() {
    let config = Config::from_toml_str(
        "[planner.requests]\nskip_max_wait_beats = 8\n[analysis.tempo]\nmin_bpm = 60.0\n",
    )
    .unwrap();
    assert_eq!(config.planner.requests.skip_max_wait_beats, 8);
    assert_eq!(config.analysis.tempo.min_bpm, 60.0);
    assert_eq!(
        config.analysis.tempo.max_bpm,
        TempoConfig::default().max_bpm
    );
}

#[test]
fn unknown_keys_are_rejected() {
    let err = Config::from_toml_str("[planner.requests]\nskip_max_wait_beat = 8\n").unwrap_err();
    assert!(matches!(err, ConfigError::Parse(_)), "{err}");
}

#[test]
fn unsupported_version_is_rejected() {
    let err = Config::from_toml_str("config_version = 99\n").unwrap_err();
    assert!(matches!(err, ConfigError::UnsupportedVersion { found: 99 }));
}

#[test]
fn invalid_values_name_the_field() {
    let cases = [
        (
            "[planner.tempo]\nsync_freely_max = 0.2\n",
            "planner.tempo.sync_freely_max",
        ),
        (
            "[analysis.tempo]\nmax_bpm = 100.0\n",
            "analysis.tempo.max_bpm",
        ),
        (
            "[analysis.key]\nhpss_freq_kernel_bins = 16\n",
            "analysis.key.hpss_freq_kernel_bins",
        ),
        ("[engine]\nblock_frames = 100\n", "engine.block_frames"),
        (
            "[engine.gain]\nlimiter_ceiling_dbtp = 1.0\n",
            "engine.gain.limiter_ceiling_dbtp",
        ),
    ];
    for (text, expected_field) in cases {
        match Config::from_toml_str(text) {
            Err(ConfigError::Invalid { field, .. }) => assert_eq!(field, expected_field),
            other => panic!("{text}: expected Invalid({expected_field}), got {other:?}"),
        }
    }
}

#[test]
fn planner_and_engine_changes_do_not_touch_the_analysis_fingerprint() {
    let base = Config::default();
    let mut changed = base.clone();
    changed.planner.requests.skip_max_wait_beats += 1;
    changed.planner.tempo.sync_freely_max = 0.04;
    changed.engine.gain.target_loudness_lufs = -10.0;
    assert_eq!(
        base.analysis.fingerprint().unwrap(),
        changed.analysis.fingerprint().unwrap()
    );
}

#[test]
fn every_analysis_change_moves_the_fingerprint() {
    let base = AnalysisConfig::default();
    let base_fp = base.fingerprint().unwrap();
    let mut variants = Vec::new();
    let mut v = base.clone();
    v.tempo.min_bpm += 1.0;
    variants.push(v);
    let mut v = base.clone();
    v.beat_tracker = BeatTrackerChoice::Dsp;
    variants.push(v);
    let mut v = base.clone();
    v.structure.prior_other = 0.5;
    variants.push(v);
    let mut v = base.clone();
    v.key.estimate_tuning = false;
    variants.push(v);
    for v in variants {
        assert_ne!(v.fingerprint().unwrap(), base_fp, "{v:?}");
    }
}

#[test]
fn stem_settings_do_not_touch_the_analysis_fingerprint() {
    // Stems are keyed by separator id and version (ADR 0024): allowing research models or
    // choosing a separator must never redo the beat analysis of a library.
    let base = AnalysisConfig::default();
    let mut changed = base.clone();
    changed.stems.allow_research_models = true;
    assert_eq!(base.fingerprint().unwrap(), changed.fingerprint().unwrap());
    let parsed = Config::from_toml_str("[analysis.stems]\nallow_research_models = true\n").unwrap();
    assert!(parsed.analysis.stems.allow_research_models);
    assert!(!Config::default().analysis.stems.allow_research_models);
}

#[test]
fn fingerprint_is_stable() {
    // If this changes, every cached analysis is invalidated. That is sometimes intended (a
    // default changed); update the constant deliberately, never casually.
    assert_eq!(
        AnalysisConfig::default().fingerprint().unwrap().to_hex(),
        include_str!("../../tests/golden/analysis_fingerprint.txt").trim()
    );
}

#[test]
fn committed_schema_and_defaults_are_current() {
    let schema = schemars::schema_for!(Config);
    let mut json = serde_json::to_string_pretty(&schema).unwrap();
    json.push('\n');
    crate::golden::check("schemas/config.schema.json", &json);

    let header = "# Default configuration, generated from dj-core (`dj config defaults`).\n\
                  # Field documentation: schemas/config.schema.json and the dj-core docs.\n\n";
    let toml = format!("{header}{}", Config::default().to_toml_string().unwrap());
    crate::golden::check("config/defaults.toml", &toml);

    let fingerprint = format!("{}\n", AnalysisConfig::default().fingerprint().unwrap());
    crate::golden::check(
        "crates/dj-core/tests/golden/analysis_fingerprint.txt",
        &fingerprint,
    );
}

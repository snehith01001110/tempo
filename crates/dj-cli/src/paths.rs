//! Default locations.

use std::path::PathBuf;

/// The state directory's name under `~/Library/Application Support`. Not the product's name
/// ([`dj_core::PRODUCT_NAME`]): renaming it would strand every library, set log and rating
/// made so far, so it changes only with a migration, when the name is chosen (ADR 0041).
const STATE_DIR_NAME: &str = "dj";

/// `$DJ_HOME`, else `~/Library/Application Support/dj`.
pub(crate) fn dj_home() -> PathBuf {
    if let Some(home) = std::env::var_os("DJ_HOME") {
        return PathBuf::from(home);
    }
    let base = std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from);
    base.join("Library/Application Support")
        .join(STATE_DIR_NAME)
}

/// Default library database.
pub(crate) fn default_db() -> PathBuf {
    dj_home().join("library.sqlite")
}

/// Model directory: `--models`, else `$DJ_MODELS_DIR`, else `$DJ_HOME/models`.
pub(crate) fn models_dir(arg: Option<PathBuf>) -> PathBuf {
    arg.or_else(|| std::env::var_os("DJ_MODELS_DIR").map(PathBuf::from))
        .unwrap_or_else(|| dj_home().join("models"))
}

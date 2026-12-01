//! Golden-file checks for generated artifacts committed to the repository (as in dj-core).

use std::path::PathBuf;

/// Compares `actual` with the committed file at `repo_relative_path`.
///
/// With `DJ_UPDATE_GOLDEN=1` the file is rewritten instead. A mismatch fails the test with the
/// command that regenerates it.
#[allow(clippy::unwrap_used)]
pub(crate) fn check(repo_relative_path: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(repo_relative_path);
    if std::env::var_os("DJ_UPDATE_GOLDEN").is_some() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        expected == actual,
        "{repo_relative_path} is out of date; regenerate with \
         `DJ_UPDATE_GOLDEN=1 cargo test -p dj-server` and review the diff"
    );
}

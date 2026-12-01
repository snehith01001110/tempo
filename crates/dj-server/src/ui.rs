//! A built UI served from memory by `dj serve --ui <dir>` (ADR 0018).
//!
//! Every file under the directory is read once at start-up. Requests never touch the file
//! system, so no request path can reach a file outside the directory.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use axum::http::{HeaderValue, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

/// Files Vite names with a content hash live here; they never change under the same name.
const HASHED_DIR: &str = "assets/";
/// Largest UI accepted, in bytes. A built operator console is far smaller; anything this big
/// is the wrong directory.
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// One file of the UI.
#[derive(Clone, Debug)]
struct UiFile {
    bytes: Vec<u8>,
    content_type: &'static str,
}

/// A built UI, held in memory.
#[derive(Clone, Debug)]
pub struct UiFiles {
    /// Keyed by path relative to the directory, with `/` separators.
    files: HashMap<String, UiFile>,
}

impl UiFiles {
    /// Reads every regular file under `dir`. Symbolic links are skipped.
    ///
    /// # Errors
    ///
    /// When the directory cannot be read, has no `index.html`, or is larger than 64 MiB.
    pub fn load(dir: &Path) -> io::Result<Self> {
        let mut files = HashMap::new();
        let mut total = 0u64;
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            for entry in std::fs::read_dir(&d)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let path = entry.path();
                if kind.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let Ok(rel) = path.strip_prefix(dir) else {
                    continue;
                };
                let Some(key) = rel
                    .components()
                    .map(|c| c.as_os_str().to_str())
                    .collect::<Option<Vec<_>>>()
                    .map(|parts| parts.join("/"))
                else {
                    // Not valid UTF-8: no URL can name it.
                    continue;
                };
                let bytes = std::fs::read(&path)?;
                total += bytes.len() as u64;
                if total > MAX_TOTAL_BYTES {
                    return Err(io::Error::other(format!(
                        "{} holds more than {} MiB; is it the built UI (ui/dist)?",
                        dir.display(),
                        MAX_TOTAL_BYTES / (1024 * 1024)
                    )));
                }
                let content_type = content_type(&key);
                files.insert(
                    key,
                    UiFile {
                        bytes,
                        content_type,
                    },
                );
            }
        }
        if !files.contains_key("index.html") {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} has no index.html; build the UI first (cd ui && npm run build)",
                    dir.display()
                ),
            ));
        }
        Ok(Self { files })
    }

    /// Number of files.
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether there are no files (never true for a loaded UI, which has `index.html`).
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Answers a request outside `/v1`: the file at that path, else `index.html` (the UI
    /// routes on the client).
    pub(crate) fn respond(&self, method: &Method, uri: &Uri) -> Response {
        if method != Method::GET && method != Method::HEAD {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        let path = uri.path().trim_start_matches('/');
        let (key, file) = match self.files.get_key_value(path) {
            Some((k, f)) if !path.is_empty() => (k.as_str(), f),
            _ => match self.files.get_key_value("index.html") {
                Some((k, f)) => (k.as_str(), f),
                None => return StatusCode::NOT_FOUND.into_response(),
            },
        };
        let cache = if key.starts_with(HASHED_DIR) {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        let mut response = (
            [
                (
                    header::CONTENT_TYPE,
                    HeaderValue::from_static(file.content_type),
                ),
                (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
                (
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ),
            ],
            file.bytes.clone(),
        )
            .into_response();
        if method == Method::HEAD {
            *response.body_mut() = axum::body::Body::empty();
        }
        response
    }
}

/// The content type of a UI file, by extension.
fn content_type(path: &str) -> &'static str {
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e);
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

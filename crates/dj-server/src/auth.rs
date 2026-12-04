//! The API's token and its command rate limit (RL-05, ADR 0019).
//!
//! Host and Origin checks (the `guard` module) keep other websites' pages out, but not another
//! program on the Mac. So the engine makes a random token at start, and a request must carry
//! it to change anything or to read anything that names a song:
//!
//! - **Needs the token:** every path under `/v1/` except the two below, including the event
//!   stream (`/v1/events`), the status, the library, tracks, artwork and transitions.
//! - **Open:** `/v1/licenses` (the notices) and `/v1/metrics` (numbers only, no song), and
//!   the built UI's files, which are the same for everyone and carry no token.
//!
//! The token travels as `Authorization: Bearer <token>`, or as the query parameter
//! `token=<token>` where a browser cannot set a header (the WebSocket, an `<img>`).
//! `dj serve --no-token` turns the check off, for development and tests only.
//!
//! **Rate limit.** Requests that change something (`POST`) are limited per client address by
//! a token bucket: [`RATE_BURST`] at once, refilled at [`RATE_PER_S`] a second, far above a
//! held key's repeat (about 30 a second). Over it the API answers `429` with `Retry-After`.

use std::collections::HashMap;
use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Commands a client may send at once.
pub const RATE_BURST: f64 = 100.0;
/// Commands a client may send per second, sustained.
pub const RATE_PER_S: f64 = 50.0;
/// The shortest token accepted from `DJ_API_TOKEN`.
pub const TOKEN_MIN_LEN: usize = 16;

/// What the API answers a request without a valid token.
pub const UNAUTHORIZED: &str = "this request needs the API token: open the console from the \
     link the engine printed (scripts/console does this), or send `Authorization: Bearer \
     <token>`";

/// The secret a client shows to use the API.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiToken(String);

impl std::fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiToken(…)")
    }
}

/// A token given from outside that is too short or holds characters a URL would mangle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenError;

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "an API token must be at least {TOKEN_MIN_LEN} characters of letters, digits, `-` and `_`"
        )
    }
}

impl std::error::Error for TokenError {}

impl ApiToken {
    /// A new random token: 32 bytes from the system's random source, as hex.
    ///
    /// # Errors
    ///
    /// When the system's random source cannot be read.
    pub fn generate() -> std::io::Result<Self> {
        let mut bytes = [0u8; 32];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// A token chosen by whoever starts the engine (`DJ_API_TOKEN`: scripts and tests that
    /// start it and then call it).
    ///
    /// # Errors
    ///
    /// When it is shorter than [`TOKEN_MIN_LEN`] or holds anything but letters, digits, `-`
    /// and `_`.
    pub fn from_text(text: &str) -> Result<Self, TokenError> {
        let ok = text.len() >= TOKEN_MIN_LEN
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if ok {
            Ok(Self(text.to_owned()))
        } else {
            Err(TokenError)
        }
    }

    /// The token's text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `given` is this token, in time that does not depend on where they differ.
    fn matches(&self, given: &str) -> bool {
        let (a, b) = (self.0.as_bytes(), given.as_bytes());
        if a.len() != b.len() {
            return false;
        }
        a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    }
}

/// Whether a path is readable without the token.
fn open_path(path: &str) -> bool {
    !(path == "/v1" || path.starts_with("/v1/")) || path == "/v1/licenses" || path == "/v1/metrics"
}

/// The token a request carries: its `Authorization: Bearer` header, else its `token` query
/// parameter.
fn presented(request: &Request) -> Option<&str> {
    if let Some(h) = request.headers().get(header::AUTHORIZATION)
        && let Ok(v) = h.to_str()
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.trim());
    }
    request
        .uri()
        .query()?
        .split('&')
        .find_map(|kv| kv.strip_prefix("token="))
}

/// A client's remaining allowance.
#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f64,
    at: Instant,
}

/// The token (none with `--no-token`) and every client's rate bucket.
#[derive(Clone, Debug)]
pub(crate) struct Auth {
    token: Option<ApiToken>,
    buckets: Arc<Mutex<HashMap<IpAddr, Bucket>>>,
}

impl Auth {
    pub(crate) fn new(token: Option<ApiToken>) -> Self {
        Self {
            token,
            buckets: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Takes one command from `client`'s bucket; false when it is empty.
    fn allow(&self, client: IpAddr, now: Instant) -> bool {
        let Ok(mut buckets) = self.buckets.lock() else {
            // A poisoned lock means a panic elsewhere on this thread; do not lock clients out.
            return true;
        };
        // Forget clients that have been quiet long enough to be full again.
        if buckets.len() > 1024 {
            buckets.retain(|_, b| now.duration_since(b.at).as_secs_f64() * RATE_PER_S < RATE_BURST);
        }
        let b = buckets.entry(client).or_insert(Bucket {
            tokens: RATE_BURST,
            at: now,
        });
        let refill = now.duration_since(b.at).as_secs_f64() * RATE_PER_S;
        b.tokens = (b.tokens + refill).min(RATE_BURST);
        b.at = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Refuses requests without the token where one is needed (`401`), and commands over the
/// rate limit (`429`).
pub(crate) async fn check(State(auth): State<Auth>, request: Request, next: Next) -> Response {
    if let Some(token) = &auth.token
        && !open_path(request.uri().path())
        && !presented(&request).is_some_and(|t| token.matches(t))
    {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Bearer")],
            UNAUTHORIZED,
        )
            .into_response();
    }
    if request.method() == Method::POST {
        let client = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map_or(IpAddr::V4(Ipv4Addr::LOCALHOST), |c| c.0.ip());
        if !auth.allow(client, Instant::now()) {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "1")],
                "too many commands at once; wait a moment and send it again",
            )
                .into_response();
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn generated_tokens_are_long_and_differ() {
        let a = ApiToken::generate().unwrap();
        let b = ApiToken::generate().unwrap();
        assert_eq!(a.as_str().len(), 64);
        assert_ne!(a, b);
        assert!(ApiToken::from_text(a.as_str()).is_ok());
        assert!(
            !format!("{a:?}").contains(a.as_str()),
            "never printed by Debug"
        );
    }

    #[test]
    fn given_tokens_must_be_long_and_plain() {
        assert!(ApiToken::from_text("0123456789abcdef").is_ok());
        assert!(ApiToken::from_text("short").is_err());
        assert!(ApiToken::from_text("0123456789abcdef&x=1").is_err());
        assert!(ApiToken::from_text("0123456789 abcdef").is_err());
    }

    #[test]
    fn a_token_matches_itself_only() {
        let t = ApiToken::from_text("0123456789abcdef").unwrap();
        assert!(t.matches("0123456789abcdef"));
        assert!(!t.matches("0123456789abcdeF"));
        assert!(!t.matches("0123456789abcde"));
        assert!(!t.matches(""));
    }

    #[test]
    fn what_is_open() {
        for p in [
            "/",
            "/index.html",
            "/assets/x.js",
            "/v1/licenses",
            "/v1/metrics",
        ] {
            assert!(open_path(p), "{p}");
        }
        for p in [
            "/v1",
            "/v1/status",
            "/v1/events",
            "/v1/commands",
            "/v1/tracks/ab/art",
            "/v1/licence",
        ] {
            assert!(!open_path(p), "{p}");
        }
    }

    #[test]
    fn the_bucket_allows_a_burst_then_its_rate() {
        let auth = Auth::new(None);
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let other = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));
        let t0 = Instant::now();
        let burst = (0..200).filter(|_| auth.allow(ip, t0)).count();
        assert_eq!(burst as f64, RATE_BURST);
        assert!(auth.allow(other, t0), "each client has its own bucket");
        // A held key: 30 a second for ten seconds is never refused.
        let auth = Auth::new(None);
        let refused = (0..300)
            .filter(|i| !auth.allow(ip, t0 + Duration::from_millis(i * 33)))
            .count();
        assert_eq!(refused, 0);
        // After the burst, one second refills the rate.
        let auth = Auth::new(None);
        (0..200).for_each(|_| {
            auth.allow(ip, t0);
        });
        let later = (0..200)
            .filter(|_| auth.allow(ip, t0 + Duration::from_secs(1)))
            .count();
        assert_eq!(later as f64, RATE_PER_S);
    }
}

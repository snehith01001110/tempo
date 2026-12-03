//! The licence file and the trial (RL-08, ADR 0040).
//!
//! Built and switched off: the `dj` binary compiles this crate in only with its
//! `licence-check` feature, which no build enables by default. With it off the app is fully
//! unlocked and nothing here runs. With it on, a set may start while the trial lasts or a valid
//! licence is in the state directory; otherwise the set that plays finishes and a new one does
//! not start. Nothing is ever deleted or locked away.
//!
//! A licence is a small text file: who it is for, the product, the major version it covers, the
//! issue date, an optional expiry and an id, signed with Ed25519. It is verified offline against
//! public keys embedded in the build (a current one and a spare): no phoning home, no machine
//! binding. A leaked licence is revoked by its id in the list the next update ships
//! ([`REVOKED`]).
//!
//! The embedded keys ([`PUBLIC_KEYS`]) are placeholders that verify nothing until the owner
//! replaces them with their own (`docs/release/licensing.md`). The private key never enters this
//! repository; the signer (`dj-licence-sign`) is a separate tool.

use std::path::Path;

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

/// The embedded public keys, as 64 hex characters each: the current one and a spare.
///
/// PLACEHOLDERS: empty, so no licence verifies. The owner replaces them with the public keys
/// printed by `dj-licence-sign public-key` for their own private keys, made offline. Never put a
/// private key here or anywhere in the repository.
pub const PUBLIC_KEYS: [&str; 2] = ["", ""];

/// Ids of licences revoked (leaked), shipped with each update.
pub const REVOKED: &[&str] = &[];

/// Days of the trial, counted from the first run.
pub const TRIAL_DAYS: u32 = 14;

/// The first line of every licence file: the format and its version.
pub const HEADER: &str = "-----BEGIN DJ LICENCE v1-----";

/// The last line of every licence file.
pub const FOOTER: &str = "-----END DJ LICENCE-----";

/// Where the licence file is kept, in the state directory.
pub const LICENCE_FILE: &str = "licence.txt";

/// Where the trial is kept, in the state directory.
pub const TRIAL_FILE: &str = "trial.json";

/// A day, counted from 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day(pub i64);

impl Day {
    /// The day a time falls on (UTC), from seconds since 1970.
    pub fn from_unix_s(s: u64) -> Self {
        Self((s / 86_400) as i64)
    }

    /// Parses `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('-');
        let y: i64 = parts.next()?.parse().ok()?;
        let m: u32 = parts.next()?.parse().ok()?;
        let d: u32 = parts.next()?.parse().ok()?;
        if parts.next().is_some() || !(1..=12).contains(&m) || d == 0 || text.len() != 10 {
            return None;
        }
        let day = Self(days_from_civil(y, m, d));
        // Rejects 2026-02-30 and the like: the day must print as it was written.
        (day.to_string() == text).then_some(day)
    }
}

impl std::fmt::Display for Day {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (y, m, d) = civil_from_days(self.0);
        write!(f, "{y:04}-{m:02}-{d:02}")
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The date of a day since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// What a licence says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Licence {
    /// The product it is for ([`dj_core::PRODUCT_NAME`] when the app checks it).
    pub product: String,
    /// Who it is for: a name, and an address if given.
    pub licensee: String,
    /// The major version it covers.
    pub major: u32,
    /// When it was issued.
    pub issued: Day,
    /// When it stops being valid (the last valid day), if ever.
    pub expires: Option<Day>,
    /// Its id, for revocation.
    pub id: String,
}

/// Why a licence was not accepted.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum LicenceError {
    /// The text is not a licence file.
    #[error("not a licence file: {0}")]
    Format(String),
    /// No key of this build signed it, or it was changed after signing.
    #[error("the signature does not match (changed after signing, or signed by another key)")]
    Signature,
    /// This build has no keys (the placeholders): nothing verifies.
    #[error("this build has no licence keys")]
    NoKeys,
    /// It is for another product.
    #[error("the licence is for {0}")]
    Product(String),
    /// It covers another major version.
    #[error("the licence covers version {0}")]
    Major(u32),
    /// It has expired.
    #[error("the licence expired on {0}")]
    Expired(Day),
    /// It was revoked.
    #[error("the licence was revoked")]
    Revoked,
}

/// Field names, in the order they are signed.
const FIELDS: [&str; 6] = ["product", "licensee", "major", "issued", "expires", "id"];

impl Licence {
    /// The exact bytes that are signed: the format's header, then each field on its own line in
    /// a fixed order (an absent expiry is left out). Line endings and spacing in the file do not
    /// matter; the fields do.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut s = format!("{HEADER}\n");
        for (name, value) in self.fields() {
            s.push_str(&format!("{name}: {value}\n"));
        }
        s.into_bytes()
    }

    fn fields(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("product", self.product.clone()),
            ("licensee", self.licensee.clone()),
            ("major", self.major.to_string()),
            ("issued", self.issued.to_string()),
        ];
        if let Some(e) = self.expires {
            v.push(("expires", e.to_string()));
        }
        v.push(("id", self.id.clone()));
        v
    }

    /// Checks the fields can be written and read back unchanged: no line breaks, nothing
    /// empty, no leading or trailing spaces.
    pub fn validate(&self) -> Result<(), LicenceError> {
        for (name, value) in self.fields() {
            if value.is_empty()
                || value.contains(['\n', '\r'])
                || value.trim() != value
                || value.chars().any(char::is_control)
            {
                return Err(LicenceError::Format(format!("bad {name}")));
            }
        }
        Ok(())
    }

    /// The licence file: the signed fields and the signature (hex).
    pub fn to_file(&self, signature: &[u8; 64]) -> String {
        let mut s = String::from_utf8_lossy(&self.signed_bytes()).into_owned();
        s.push_str(&format!("signature: {}\n{FOOTER}\n", hex(signature)));
        s
    }

    /// Reads a licence file: its fields and its signature, not yet verified.
    pub fn parse(text: &str) -> Result<(Self, [u8; 64]), LicenceError> {
        let bad = |what: &str| LicenceError::Format(what.to_owned());
        let mut lines = text
            .lines()
            .map(str::trim)
            .skip_while(|l| l.is_empty())
            .take_while(|l| *l != FOOTER);
        if lines.next() != Some(HEADER) {
            return Err(bad("no header"));
        }
        let mut values: [Option<String>; 6] = Default::default();
        let mut signature = None;
        for line in lines.filter(|l| !l.is_empty()) {
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| bad("a line without a name"))?;
            let (name, value) = (name.trim(), value.trim().to_owned());
            if name == "signature" {
                if signature.replace(value).is_some() {
                    return Err(bad("two signatures"));
                }
                continue;
            }
            let i = FIELDS
                .iter()
                .position(|f| *f == name)
                .ok_or_else(|| bad("an unknown field"))?;
            if values[i].replace(value).is_some() {
                return Err(bad("a field given twice"));
            }
        }
        let [product, licensee, major, issued, expires, id] = values;
        let need = |v: Option<String>, what: &str| v.ok_or_else(|| bad(what));
        let licence = Self {
            product: need(product, "no product")?,
            licensee: need(licensee, "no licensee")?,
            major: need(major, "no major version")?
                .parse()
                .map_err(|_| bad("a bad major version"))?,
            issued: Day::parse(&need(issued, "no issue date")?).ok_or_else(|| bad("a bad date"))?,
            expires: match expires {
                Some(e) => Some(Day::parse(&e).ok_or_else(|| bad("a bad date"))?),
                None => None,
            },
            id: need(id, "no id")?,
        };
        licence.validate()?;
        let signature = unhex::<64>(&signature.ok_or_else(|| bad("no signature"))?)
            .ok_or_else(|| bad("a bad signature"))?;
        Ok((licence, signature))
    }
}

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `N` bytes from `2 N` hex digits.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != 2 * N || !text.is_ascii() {
        return None;
    }
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Checks licences: the keys this build trusts, the revoked ids, and the product and major
/// version they must cover.
#[derive(Clone, Debug)]
pub struct Verifier {
    keys: Vec<VerifyingKey>,
    revoked: Vec<String>,
    product: String,
    major: u32,
}

impl Verifier {
    /// The build's own: [`PUBLIC_KEYS`] (placeholders: none), [`REVOKED`], this product and
    /// this major version.
    pub fn embedded() -> Self {
        let keys: Vec<[u8; 32]> = PUBLIC_KEYS.iter().filter_map(|k| unhex::<32>(k)).collect();
        let major = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap_or(0);
        Self::new(&keys, REVOKED, dj_core::PRODUCT_NAME, major)
    }

    /// With these public keys (invalid ones are dropped), revoked ids, product and major version.
    pub fn new(keys: &[[u8; 32]], revoked: &[&str], product: &str, major: u32) -> Self {
        Self {
            keys: keys
                .iter()
                .filter_map(|k| VerifyingKey::from_bytes(k).ok())
                .collect(),
            revoked: revoked.iter().map(|s| (*s).to_owned()).collect(),
            product: product.to_owned(),
            major,
        }
    }

    /// Whether any key is known (the placeholders give none).
    pub fn has_keys(&self) -> bool {
        !self.keys.is_empty()
    }

    /// Verifies a licence file as of `today`: signed by one of the keys, for this product and
    /// major version, not expired, not revoked.
    pub fn verify(&self, text: &str, today: Day) -> Result<Licence, LicenceError> {
        let (licence, signature) = Licence::parse(text)?;
        if self.keys.is_empty() {
            return Err(LicenceError::NoKeys);
        }
        let signature = Signature::from_bytes(&signature);
        let message = licence.signed_bytes();
        if !self
            .keys
            .iter()
            .any(|k| k.verify_strict(&message, &signature).is_ok())
        {
            return Err(LicenceError::Signature);
        }
        if licence.product != self.product {
            return Err(LicenceError::Product(licence.product));
        }
        if licence.major != self.major {
            return Err(LicenceError::Major(licence.major));
        }
        if let Some(e) = licence.expires
            && today > e
        {
            return Err(LicenceError::Expired(e));
        }
        if self.revoked.contains(&licence.id) {
            return Err(LicenceError::Revoked);
        }
        Ok(licence)
    }
}

/// The trial as kept in the state directory: when the first run was, and the latest time seen
/// since. Time only moves forward for it: a clock set back never gives days back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trial {
    /// Seconds since 1970 of the first run.
    pub first_run_s: u64,
    /// The latest time seen, in seconds since 1970.
    pub last_seen_s: u64,
}

impl Trial {
    /// Seconds of the trial left at `now_s`, of `days`, having seen `now_s` (the latest time
    /// seen moves forward only).
    pub fn remaining_s(&mut self, days: u32, now_s: u64) -> u64 {
        self.last_seen_s = self.last_seen_s.max(now_s);
        let used = self.last_seen_s.saturating_sub(self.first_run_s);
        (u64::from(days) * 86_400).saturating_sub(used)
    }
}

/// Reads the trial from `dir` (starting it at `now_s` if there is none, or it cannot be read),
/// advances it to `now_s` and stores it. Returns the seconds left of `days`.
pub fn trial(dir: &Path, days: u32, now_s: u64) -> std::io::Result<u64> {
    let path = dir.join(TRIAL_FILE);
    let mut t = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Trial>(&s).ok())
        .unwrap_or(Trial {
            first_run_s: now_s,
            last_seen_s: now_s,
        });
    let left = t.remaining_s(days, now_s);
    let text = serde_json::to_string(&t).map_err(std::io::Error::other)?;
    std::fs::create_dir_all(dir)?;
    std::fs::write(&path, text)?;
    Ok(left)
}

/// Whether a new set may start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    /// A valid licence is in the state directory.
    Licensed(Licence),
    /// No valid licence; the trial has this many seconds left.
    Trial {
        /// Seconds left.
        left_s: u64,
        /// Why the licence file, if there is one, was not accepted.
        licence: Option<String>,
    },
    /// No valid licence and the trial is over: the set playing finishes, a new one does not
    /// start.
    Ended {
        /// Why the licence file, if there is one, was not accepted.
        licence: Option<String>,
    },
}

impl Access {
    /// Whether a new set may start.
    pub fn may_start(&self) -> bool {
        !matches!(self, Self::Ended { .. })
    }
}

/// Where the state directory stands at `now_s`: its licence file checked by `verifier`, else
/// its trial of `days` (started on the first call).
pub fn access(dir: &Path, verifier: &Verifier, days: u32, now_s: u64) -> Access {
    let licence = match std::fs::read_to_string(dir.join(LICENCE_FILE)) {
        Ok(text) => match verifier.verify(&text, Day::from_unix_s(now_s)) {
            Ok(l) => return Access::Licensed(l),
            Err(e) => Some(e.to_string()),
        },
        Err(_) => None,
    };
    // A trial that cannot be stored still counts from now: the app never locks for a disk
    // error.
    let left_s = trial(dir, days, now_s).unwrap_or(u64::from(days) * 86_400);
    if left_s > 0 {
        Access::Trial { left_s, licence }
    } else {
        Access::Ended { licence }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn dates_round_trip() {
        for text in ["1970-01-01", "2000-02-29", "2026-12-03", "2099-12-31"] {
            assert_eq!(Day::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(Day::parse("1970-01-02"), Some(Day(1)));
        assert_eq!(
            Day::parse("2026-12-03"),
            Some(Day::from_unix_s(1_796_256_000 + 86_399))
        );
        for bad in [
            "2026-02-30",
            "2026-13-01",
            "2026-1-01",
            "yesterday",
            "2026-12-03-1",
        ] {
            assert_eq!(Day::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn hex_round_trips() {
        let b = [0u8, 1, 0xab, 0xff];
        assert_eq!(unhex::<4>(&hex(&b)), Some(b));
        assert_eq!(unhex::<4>("00"), None);
        assert_eq!(unhex::<1>("zz"), None);
    }

    #[test]
    fn the_placeholders_verify_nothing() {
        let v = Verifier::embedded();
        assert!(!v.has_keys());
        assert!(PUBLIC_KEYS.iter().all(|k| k.is_empty()));
    }
}

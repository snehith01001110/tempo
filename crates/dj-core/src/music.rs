//! Keys, modes, and their places on the circle of fifths (key codes, ADR 0041).

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A pitch class: 0 = C, 1 = C♯/D♭, …, 11 = B.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct PitchClass(u8);

impl PitchClass {
    /// Pitch class from any integer semitone count (wraps modulo 12).
    pub fn wrapping(semitones: i32) -> Self {
        // rem_euclid(12) is always in 0..12, so the narrowing cannot truncate.
        Self(semitones.rem_euclid(12) as u8)
    }

    /// The pitch class as 0..=11.
    pub const fn index(self) -> u8 {
        self.0
    }

    /// Transposes by `semitones`, wrapping.
    pub fn transpose(self, semitones: i32) -> Self {
        Self::wrapping(i32::from(self.0) + semitones)
    }

    /// Conventional DJ-software spelling (sharps except B♭, E♭ and A♭).
    pub const fn name(self) -> &'static str {
        const NAMES: [&str; 12] = [
            "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ];
        NAMES[self.0 as usize]
    }
}

/// A pitch-class number outside 0..=11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("pitch class must be within 0..=11, got {0}")]
pub struct PitchClassError(pub u8);

impl TryFrom<u8> for PitchClass {
    type Error = PitchClassError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value < 12 {
            Ok(Self(value))
        } else {
            Err(PitchClassError(value))
        }
    }
}

impl From<PitchClass> for u8 {
    fn from(pc: PitchClass) -> Self {
        pc.0
    }
}

impl JsonSchema for PitchClass {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "PitchClass".into()
    }

    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "integer",
            "minimum": 0,
            "maximum": 11,
            "description": "Pitch class: 0 = C, 1 = C#/Db, ..., 11 = B."
        })
    }
}

/// Major or minor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Major (`d` in Open Key notation).
    Major,
    /// Natural/harmonic minor (`m` in Open Key notation).
    Minor,
}

/// A musical key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    /// The tonic.
    pub tonic: PitchClass,
    /// Major or minor.
    pub mode: Mode,
}

impl Key {
    /// Builds a key.
    pub const fn new(tonic: PitchClass, mode: Mode) -> Self {
        Self { tonic, mode }
    }

    /// Where this key sits on the circle of fifths, with its mode. C major and A minor are at
    /// the top (step 0); a relative minor shares its major's step.
    pub fn circle_position(self) -> CirclePosition {
        // A relative minor sits 3 semitones below its major.
        let major_tonic = match self.mode {
            Mode::Major => self.tonic,
            Mode::Minor => self.tonic.transpose(3),
        };
        // Steps of fifths from C: 7 is self-inverse modulo 12 (7 * 7 = 49 = 1 mod 12).
        let fifths = (u32::from(major_tonic.index()) * 7) % 12;
        // fifths is in 0..12 by construction.
        CirclePosition {
            fifths: fifths as u8,
            mode: self.mode,
        }
    }

    /// The key at `position` on the circle of fifths.
    pub fn from_circle_position(position: CirclePosition) -> Self {
        let major_tonic = PitchClass::wrapping(i32::from(position.fifths % 12) * 7);
        match position.mode {
            Mode::Major => Key::new(major_tonic, Mode::Major),
            Mode::Minor => Key::new(major_tonic.transpose(-3), Mode::Minor),
        }
    }

    /// How this key relates to `other` for harmonic mixing.
    pub fn relation(self, other: Key) -> KeyRelation {
        self.circle_position().relation(other.circle_position())
    }

    /// Transposes the key by `semitones`.
    pub fn transpose(self, semitones: i32) -> Self {
        Key::new(self.tonic.transpose(semitones), self.mode)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = match self.mode {
            Mode::Major => "",
            Mode::Minor => "m",
        };
        write!(f, "{}{suffix}", self.tonic.name())
    }
}

/// A key's place on the circle of fifths and its mode: what a key code such as Open Key's `1m`
/// names (ADR 0041).
///
/// It is shown in Open Key notation (`1d` = C major, `1m` = A minor, each step a fifth up).
/// It parses from Open Key and from the number-and-letter codes some DJ software writes into
/// tags (`8B` = C major, `8A` = A minor), so tags and records written by earlier builds read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct CirclePosition {
    /// Fifths above C major (or A minor), 0..=11.
    pub fifths: u8,
    /// Major or minor.
    pub mode: Mode,
}

/// How two keys relate for harmonic mixing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyRelation {
    /// The same key.
    Same,
    /// A fifth apart, same mode: one step on the circle of fifths.
    Adjacent,
    /// The same step, other mode (relative major/minor).
    Relative,
    /// Anything else: overlapping tonal content will clash.
    Clash,
}

impl CirclePosition {
    /// How `self` relates to `other` on the circle of fifths.
    pub fn relation(self, other: CirclePosition) -> KeyRelation {
        let diff = (i32::from(self.fifths) - i32::from(other.fifths)).rem_euclid(12);
        match (diff, self.mode == other.mode) {
            (0, true) => KeyRelation::Same,
            (1 | 11, true) => KeyRelation::Adjacent,
            (0, false) => KeyRelation::Relative,
            _ => KeyRelation::Clash,
        }
    }

    /// The Open Key number, 1..=12 (1 = C major or A minor).
    pub fn open_key_number(self) -> u8 {
        self.fifths % 12 + 1
    }

    /// The number of the number-and-letter codes, 1..=12 (8 = C major or A minor).
    pub fn letter_code_number(self) -> u8 {
        (self.fifths % 12 + 7) % 12 + 1
    }

    /// The Open Key code, such as `1m` or `12d`. The same as `to_string()`.
    pub fn open_key(self) -> String {
        let mode = match self.mode {
            Mode::Major => 'd',
            Mode::Minor => 'm',
        };
        format!("{}{mode}", self.open_key_number())
    }

    /// The number-and-letter code, such as `8A` (minor) or `8B` (major).
    pub fn letter_code(self) -> String {
        let letter = match self.mode {
            Mode::Major => 'B',
            Mode::Minor => 'A',
        };
        format!("{}{letter}", self.letter_code_number())
    }
}

impl fmt::Display for CirclePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.open_key())
    }
}

/// Text that is not a key code like `1m`, `12d`, `8A` or `12B`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a key code: {0:?}")]
pub struct KeyCodeParseError(pub String);

impl FromStr for CirclePosition {
    type Err = KeyCodeParseError;

    /// Reads an Open Key code (`1m`, `1d`) or a number-and-letter code (`8A`, `8B`); case is
    /// ignored.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || KeyCodeParseError(s.to_owned());
        let s_trim = s.trim();
        let Some((split, last)) = s_trim.char_indices().last() else {
            return Err(err());
        };
        let number: u8 = s_trim[..split].parse().map_err(|_| err())?;
        if !(1..=12).contains(&number) {
            return Err(err());
        }
        let (mode, fifths) = match last.to_ascii_lowercase() {
            'm' => (Mode::Minor, number - 1),
            'd' => (Mode::Major, number - 1),
            'a' => (Mode::Minor, (number + 4) % 12),
            'b' => (Mode::Major, (number + 4) % 12),
            _ => return Err(err()),
        };
        Ok(CirclePosition { fifths, mode })
    }
}

/// A key estimate with its confidence.
///
/// `key` is `None` when the track is percussive or atonal: the detector reports that it does not
/// know rather than guessing. The planner then treats key as irrelevant for this track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KeyEstimate {
    /// The estimated key, if the track is tonal enough to have one.
    pub key: Option<Key>,
    /// Confidence in `key`, 0..1. Zero when `key` is `None`.
    pub confidence: f32,
    /// How tonal the harmonic content is, 0..1 (chroma contrast).
    pub tonalness: f32,
    /// Share of spectral energy in the harmonic part after harmonic-percussive separation, 0..1.
    pub harmonic_ratio: f32,
    /// How clearly a key wins (AN-05): the correlation of the best-fitting key's profile with
    /// the track's pitch classes less the second best's, 0..2 (small when they are close,
    /// whichever of the two a tie-break chose). Zero when `key` is `None` and in analyses made
    /// before it existed.
    #[serde(default)]
    pub margin: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc(i: u8) -> PitchClass {
        PitchClass::try_from(i).unwrap()
    }

    fn pos(s: &str) -> CirclePosition {
        s.parse().unwrap()
    }

    #[test]
    fn reference_key_codes() {
        // (key, Open Key, number-and-letter code)
        let cases = [
            (Key::new(pc(0), Mode::Major), "1d", "8B"),  // C
            (Key::new(pc(9), Mode::Minor), "1m", "8A"),  // Am
            (Key::new(pc(7), Mode::Major), "2d", "9B"),  // G
            (Key::new(pc(5), Mode::Major), "12d", "7B"), // F
            (Key::new(pc(4), Mode::Minor), "2m", "9A"),  // Em
            (Key::new(pc(11), Mode::Major), "6d", "1B"), // B
            (Key::new(pc(8), Mode::Minor), "6m", "1A"),  // Abm
            (Key::new(pc(6), Mode::Major), "7d", "2B"),  // F#
            (Key::new(pc(3), Mode::Minor), "7m", "2A"),  // Ebm
            (Key::new(pc(1), Mode::Major), "8d", "3B"),  // Db
            (Key::new(pc(5), Mode::Minor), "9m", "4A"),  // Fm
            (Key::new(pc(2), Mode::Minor), "12m", "7A"), // Dm
            (Key::new(pc(4), Mode::Major), "5d", "12B"), // E
            (Key::new(pc(1), Mode::Minor), "5m", "12A"), // C#m
        ];
        for (key, open, letter) in cases {
            let p = key.circle_position();
            assert_eq!(p.to_string(), open, "{key}");
            assert_eq!(p.open_key(), open, "{key}");
            assert_eq!(p.letter_code(), letter, "{key}");
            assert_eq!(Key::from_circle_position(pos(open)), key, "{open}");
            assert_eq!(Key::from_circle_position(pos(letter)), key, "{letter}");
            assert_eq!(pos(&open.to_uppercase()), p);
            assert_eq!(pos(&letter.to_lowercase()), p);
        }
    }

    #[test]
    fn all_24_keys_round_trip_and_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for tonic in 0..12 {
            for mode in [Mode::Major, Mode::Minor] {
                let key = Key::new(pc(tonic), mode);
                let p = key.circle_position();
                assert!(p.fifths < 12);
                assert!((1..=12).contains(&p.open_key_number()));
                assert!((1..=12).contains(&p.letter_code_number()));
                assert_eq!(Key::from_circle_position(p), key);
                assert_eq!(pos(&p.open_key()), p);
                assert_eq!(pos(&p.letter_code()), p);
                assert!(seen.insert(p));
            }
        }
        assert_eq!(seen.len(), 24);
    }

    #[test]
    fn relations() {
        let c = pos("1d");
        assert_eq!(c.relation(pos("1d")), KeyRelation::Same);
        assert_eq!(c.relation(pos("2d")), KeyRelation::Adjacent);
        assert_eq!(c.relation(pos("12d")), KeyRelation::Adjacent);
        assert_eq!(c.relation(pos("1m")), KeyRelation::Relative);
        assert_eq!(c.relation(pos("2m")), KeyRelation::Clash);
        assert_eq!(pos("5m").relation(pos("6m")), KeyRelation::Adjacent);
        // The two notations name the same places.
        assert_eq!(c.relation(pos("8B")), KeyRelation::Same);
        assert_eq!(pos("12A").relation(pos("1A")), KeyRelation::Adjacent);
        let (am, em) = (Key::new(pc(9), Mode::Minor), Key::new(pc(4), Mode::Minor));
        assert_eq!(am.relation(em), KeyRelation::Adjacent);
    }

    #[test]
    fn key_code_parse_rejects_garbage() {
        for s in [
            "", "A", "0A", "13B", "8C", "x8A", "8é", "é", "0m", "13d", "1x", "m",
        ] {
            assert!(s.parse::<CirclePosition>().is_err(), "{s}");
        }
    }

    #[test]
    fn a_fifth_up_is_one_step_clockwise() {
        for tonic in 0..12 {
            for mode in [Mode::Major, Mode::Minor] {
                let key = Key::new(pc(tonic), mode);
                assert_eq!(key.relation(key.transpose(7)), KeyRelation::Adjacent);
                let up = key.transpose(7).circle_position().fifths;
                assert_eq!(up, (key.circle_position().fifths + 1) % 12);
            }
        }
    }
}

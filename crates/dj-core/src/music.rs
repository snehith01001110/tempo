//! Keys, modes and Camelot notation.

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
    /// Major (Camelot letter B).
    Major,
    /// Natural/harmonic minor (Camelot letter A).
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

    /// Camelot code of this key. 8B = C major, 8A = A minor.
    pub fn camelot(self) -> Camelot {
        // Moving one fifth up (7 semitones) moves one step clockwise. C major is 8B and A minor
        // is 8A; a relative minor sits 3 semitones below its major.
        let major_tonic = match self.mode {
            Mode::Major => self.tonic,
            Mode::Minor => self.tonic.transpose(3),
        };
        // Steps of fifths from C: 7 is self-inverse modulo 12 (7 * 7 = 49 = 1 mod 12).
        let fifths_from_c = (u32::from(major_tonic.index()) * 7) % 12;
        let number = ((fifths_from_c + 7) % 12) + 1; // C -> 8
        let letter = match self.mode {
            Mode::Major => CamelotLetter::B,
            Mode::Minor => CamelotLetter::A,
        };
        // number is in 1..=12 by construction.
        Camelot {
            number: number as u8,
            letter,
        }
    }

    /// The key with the given Camelot code.
    pub fn from_camelot(code: Camelot) -> Self {
        let fifths_from_c = (i32::from(code.number) - 8).rem_euclid(12);
        let major_tonic = PitchClass::wrapping(fifths_from_c * 7);
        match code.letter {
            CamelotLetter::B => Key::new(major_tonic, Mode::Major),
            CamelotLetter::A => Key::new(major_tonic.transpose(-3), Mode::Minor),
        }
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

/// Camelot wheel letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum CamelotLetter {
    /// Minor keys.
    A,
    /// Major keys.
    B,
}

/// A Camelot code such as `8A`: the circle of fifths numbered 1..=12, A for minor, B for major.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Camelot {
    /// Position on the wheel, 1..=12.
    pub number: u8,
    /// A (minor) or B (major).
    pub letter: CamelotLetter,
}

/// How two keys relate for harmonic mixing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyRelation {
    /// Same Camelot code.
    Same,
    /// ±1 on the wheel with the same letter (a fifth apart).
    Adjacent,
    /// Same number, other letter (relative major/minor).
    Relative,
    /// Anything else: overlapping tonal content will clash.
    Clash,
}

impl Camelot {
    /// How `self` relates to `other` on the wheel.
    pub fn relation(self, other: Camelot) -> KeyRelation {
        let diff = (i32::from(self.number) - i32::from(other.number)).rem_euclid(12);
        match (diff, self.letter == other.letter) {
            (0, true) => KeyRelation::Same,
            (1 | 11, true) => KeyRelation::Adjacent,
            (0, false) => KeyRelation::Relative,
            _ => KeyRelation::Clash,
        }
    }
}

impl fmt::Display for Camelot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let letter = match self.letter {
            CamelotLetter::A => 'A',
            CamelotLetter::B => 'B',
        };
        write!(f, "{}{letter}", self.number)
    }
}

/// Text that is not a Camelot code like `8A` or `12B`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a Camelot code: {0:?}")]
pub struct CamelotParseError(pub String);

impl FromStr for Camelot {
    type Err = CamelotParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || CamelotParseError(s.to_owned());
        let s_trim = s.trim();
        let Some((split, last)) = s_trim.char_indices().last() else {
            return Err(err());
        };
        let num = &s_trim[..split];
        let letter = match last {
            'A' | 'a' => CamelotLetter::A,
            'B' | 'b' => CamelotLetter::B,
            _ => return Err(err()),
        };
        let number: u8 = num.parse().map_err(|_| err())?;
        if !(1..=12).contains(&number) {
            return Err(err());
        }
        Ok(Camelot { number, letter })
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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pc(i: u8) -> PitchClass {
        PitchClass::try_from(i).unwrap()
    }

    #[test]
    fn reference_camelot_codes() {
        let cases = [
            (Key::new(pc(0), Mode::Major), "8B"),  // C
            (Key::new(pc(9), Mode::Minor), "8A"),  // Am
            (Key::new(pc(7), Mode::Major), "9B"),  // G
            (Key::new(pc(5), Mode::Major), "7B"),  // F
            (Key::new(pc(4), Mode::Minor), "9A"),  // Em
            (Key::new(pc(11), Mode::Major), "1B"), // B
            (Key::new(pc(8), Mode::Minor), "1A"),  // Abm
            (Key::new(pc(6), Mode::Major), "2B"),  // F#
            (Key::new(pc(3), Mode::Minor), "2A"),  // Ebm
            (Key::new(pc(1), Mode::Major), "3B"),  // Db
            (Key::new(pc(5), Mode::Minor), "4A"),  // Fm
            (Key::new(pc(2), Mode::Minor), "7A"),  // Dm
            (Key::new(pc(4), Mode::Major), "12B"), // E
            (Key::new(pc(1), Mode::Minor), "12A"), // C#m
        ];
        for (key, code) in cases {
            assert_eq!(key.camelot().to_string(), code, "{key}");
            assert_eq!(Key::from_camelot(code.parse().unwrap()), key, "{code}");
        }
    }

    #[test]
    fn all_24_keys_round_trip_and_are_distinct() {
        let mut seen = std::collections::HashSet::new();
        for tonic in 0..12 {
            for mode in [Mode::Major, Mode::Minor] {
                let key = Key::new(pc(tonic), mode);
                let code = key.camelot();
                assert!((1..=12).contains(&code.number));
                assert_eq!(Key::from_camelot(code), key);
                assert!(seen.insert(code));
            }
        }
        assert_eq!(seen.len(), 24);
    }

    #[test]
    fn relations() {
        let c8b: Camelot = "8B".parse().unwrap();
        assert_eq!(c8b.relation("8B".parse().unwrap()), KeyRelation::Same);
        assert_eq!(c8b.relation("9B".parse().unwrap()), KeyRelation::Adjacent);
        assert_eq!(c8b.relation("7B".parse().unwrap()), KeyRelation::Adjacent);
        assert_eq!(c8b.relation("8A".parse().unwrap()), KeyRelation::Relative);
        assert_eq!(c8b.relation("9A".parse().unwrap()), KeyRelation::Clash);
        let c12a: Camelot = "12A".parse().unwrap();
        assert_eq!(c12a.relation("1A".parse().unwrap()), KeyRelation::Adjacent);
    }

    #[test]
    fn camelot_parse_rejects_garbage() {
        for s in ["", "A", "0A", "13B", "8C", "x8A", "8é", "é"] {
            assert!(s.parse::<Camelot>().is_err(), "{s}");
        }
    }

    #[test]
    fn a_fifth_up_is_one_step_clockwise() {
        for tonic in 0..12 {
            for mode in [Mode::Major, Mode::Minor] {
                let key = Key::new(pc(tonic), mode);
                assert_eq!(
                    key.camelot().relation(key.transpose(7).camelot()),
                    KeyRelation::Adjacent
                );
            }
        }
    }
}

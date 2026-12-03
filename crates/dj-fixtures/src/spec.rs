//! Declarative fixture specifications.

use dj_core::analysis::SectionRole;
use dj_core::music::Key;
use serde::{Deserialize, Serialize};

/// Everything needed to render one fixture deterministically.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureSpec {
    /// Unique name; also the output file stem.
    pub name: String,
    /// What the fixture exercises, for humans.
    pub purpose: String,
    /// Seed for all noise sources.
    pub seed: u64,
    /// Output sample rate.
    pub sample_rate_hz: u32,
    /// Beats per bar (4 for 4/4, 3 for 3/4).
    pub beats_per_bar: u8,
    /// Beats of anacrusis before bar 1 (a pickup fill). 0 for none.
    pub pickup_beats: u8,
    /// Digital silence before the first event, in seconds.
    pub lead_silence_s: f64,
    /// Digital silence after the end-of-track fade, in seconds.
    pub tail_silence_s: f64,
    /// Key of all pitched material. `None` renders no pitched material at all (atonal).
    pub key: Option<Key>,
    /// Tempo map.
    pub tempo: TempoMap,
    /// Kick drum sound.
    pub kick: KickSound,
    /// Swing applied to off-beat subdivisions.
    pub swing: Swing,
    /// Gain after peak normalization to -1 dBFS, in dB (0 or negative).
    pub level_db: f32,
    /// Sections in order, starting at bar 1.
    pub sections: Vec<SectionSpec>,
    /// Expected tempo-octave ambiguity: a tracker may report this tempo instead, as long as it
    /// stores the true tempo as the alternate (or vice versa).
    pub acceptable_alt_bpm: Option<f64>,
    /// The fixture is built so that a 4/4 downbeat phase cannot or should not be determined
    /// (kick only throughout, or 3/4): analysis should report low meter confidence.
    pub expect_low_meter_confidence: bool,
    /// A recorded fade-out over the last this-many seconds of the music (as pop records end):
    /// the level falls 40 dB, linear in dB. 0 for a cold ending.
    #[serde(default)]
    pub fade_out_s: f64,
    /// Stops: everything cut to digital silence for a moment while the song's clock runs on (a
    /// record's break before a drop, an edit's gap). Empty for none.
    #[serde(default)]
    pub stops: Vec<Stop>,
}

/// A stop: digital silence from `at_s` for `length_s` seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stop {
    /// Start, in seconds of the file.
    pub at_s: f64,
    /// Length, in seconds.
    pub length_s: f64,
}

impl FixtureSpec {
    /// The same song made about `seconds` long, with no seams: its body (every section between
    /// the first and the last) repeats in order until the song reaches the length; the intro
    /// stays first and the outro last. A song of one or two sections repeats them all. Named
    /// `<name>_<seconds>s`. Tempo changes stay at their bars; stops at their times.
    pub fn at_length(&self, seconds: f64) -> FixtureSpec {
        let bar_s = f64::from(self.beats_per_bar.max(1)) * 60.0 / self.tempo.start_bpm.max(1.0);
        let bars = |s: &[SectionSpec]| s.iter().map(|x| f64::from(x.bars)).sum::<f64>();
        let (head, body, tail): (Vec<SectionSpec>, Vec<SectionSpec>, Vec<SectionSpec>) =
            if self.sections.len() >= 3 {
                let n = self.sections.len();
                (
                    vec![self.sections[0].clone()],
                    self.sections[1..n - 1].to_vec(),
                    vec![self.sections[n - 1].clone()],
                )
            } else {
                (Vec::new(), self.sections.clone(), Vec::new())
            };
        let mut sections = head;
        // The body plays whole at least once, then its sections again in order until the
        // song is long enough.
        let mut k = 0;
        while !body.is_empty()
            && (k < body.len() || (bars(&sections) + bars(&tail)) * bar_s < seconds)
        {
            sections.push(body[k % body.len()].clone());
            k += 1;
        }
        sections.extend(tail);
        FixtureSpec {
            name: format!("{}_{}s", self.name, seconds.round()),
            purpose: format!("{} Made about {:.0} s long.", self.purpose, seconds),
            sections,
            ..self.clone()
        }
    }
}

/// Tempo as a function of beat position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoMap {
    /// Tempo at the first beat (including pickup beats), in BPM.
    pub start_bpm: f64,
    /// Changes in bar order.
    pub changes: Vec<TempoChange>,
    /// Optional periodic drift on top of the map (a live drummer's wobble).
    pub wobble: Option<Wobble>,
}

/// A tempo change starting at a bar.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TempoChange {
    /// Bar (1-based) where the change starts.
    pub at_bar: u32,
    /// Tempo reached at the end of the change, in BPM.
    pub to_bpm: f64,
    /// Bars over which tempo moves linearly (per beat) to `to_bpm`. 0 = an instant step.
    pub over_bars: u32,
}

/// Sinusoidal tempo drift.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wobble {
    /// Peak deviation as a fraction of tempo (0.008 = ±0.8%).
    pub depth: f64,
    /// Period in bars.
    pub period_bars: f64,
}

/// Kick drum attack. The onset time (ground truth) is the start of the attack in both cases.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KickSound {
    /// Raised-cosine attack ramp length, in milliseconds.
    pub attack_ms: f32,
    /// Add a short broadband click at the onset (a "sharp" kick).
    pub click: bool,
}

impl KickSound {
    /// A modern dance kick: almost instant attack with a click.
    pub const SHARP: KickSound = KickSound {
        attack_ms: 0.3,
        click: true,
    };
    /// A soft, rounded kick: slow attack, no click.
    pub const SOFT: KickSound = KickSound {
        attack_ms: 12.0,
        click: false,
    };
    /// The default kick used by most fixtures.
    pub const DEFAULT: KickSound = KickSound {
        attack_ms: 1.0,
        click: false,
    };
}

/// Swing: the second subdivision of each pair is delayed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Swing {
    /// Position of the off-beat within its pair, as a fraction of the pair (0.5 = straight,
    /// 0.667 = triplet swing).
    pub ratio: f64,
    /// Subdivision being swung, in beats (0.5 = eighths, 0.25 = sixteenths).
    pub unit_beats: f64,
}

impl Swing {
    /// No swing.
    pub const STRAIGHT: Swing = Swing {
        ratio: 0.5,
        unit_beats: 0.5,
    };

    /// Moves a position (in beats within the bar) according to the swing.
    pub fn apply(self, position_beats: f64) -> f64 {
        let pair = 2.0 * self.unit_beats;
        let k = (position_beats / pair).floor();
        let within = position_beats - k * pair;
        if (within - self.unit_beats).abs() < 1e-9 {
            k * pair + self.ratio * pair
        } else {
            position_beats
        }
    }
}

/// One section of the arrangement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionSpec {
    /// Length in bars.
    pub bars: u32,
    /// Role, recorded as ground truth.
    pub role: SectionRole,
    /// Energy 0..1: scales instrument levels and density; recorded as ground truth.
    pub energy: f32,
    /// Drum pattern.
    pub drums: DrumPattern,
    /// Hi-hat pattern.
    pub hats: HatPattern,
    /// Bassline on chord roots.
    pub bass: bool,
    /// Sustained chord pad.
    pub chords: bool,
    /// Sixteenth-note arpeggio lead.
    pub lead: bool,
    /// Crash cymbal on the section's first downbeat.
    pub crash: bool,
    /// A sung part.
    #[serde(default)]
    pub vocal: Vocal,
    /// What the section is in song terms, recorded as ground truth (`None`: not labelled).
    #[serde(default)]
    pub part: Option<Part>,
}

impl SectionSpec {
    /// The same section with a sung part.
    pub fn sung(mut self, vocal: Vocal) -> Self {
        self.vocal = vocal;
        self
    }

    /// The same section labelled as `part`.
    pub fn as_part(mut self, part: Part) -> Self {
        self.part = Some(part);
        self
    }
}

/// A synthetic sung part: a formant-shaped voice on the chord tones, in lines with gaps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Vocal {
    /// No voice.
    #[default]
    None,
    /// Rhythmic syllables on eighths, in 4-bar lines that rest in their last bar.
    Verse,
    /// Long sung notes, higher and louder, in 4-bar lines that rest on their last beat.
    Hook,
}

/// What a section is, in song terms (ground truth for the mix map).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Before the song proper.
    Intro,
    /// A verse.
    Verse,
    /// The hook (chorus).
    Hook,
    /// A bridge or middle eight.
    Bridge,
    /// A breakdown: drums out, tension.
    Breakdown,
    /// A build towards a drop.
    Build,
    /// The drop.
    Drop,
    /// After the song proper.
    Outro,
}

/// Kick and snare patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrumPattern {
    /// No drums.
    None,
    /// A kick on every beat and nothing else (the typical DJ-friendly intro and outro).
    KickOnly,
    /// Kick on every beat, clap/snare on 2 and 4.
    FourOnFloor,
    /// Kick on 1 and 3, snare on 2 and 4.
    Backbeat,
    /// Syncopated boom-bap: kick on 1, the "a" of 2 and the "and" of 3; snare on 2 and 4.
    HipHop,
    /// Reggaeton dembow: kick on every beat, snare on the 3-3-2 sixteenth pattern.
    Dembow,
    /// Half-time feel: kick on 1, snare on 3.
    HalfTime,
    /// Drum and bass break: kick on 1 and the "and" of 3, snare on 2 and 4.
    Breakbeat,
    /// Snare and toms only (pitched noise), no kick: percussive but not a four-on-the-floor.
    Percussion,
}

/// Hi-hat patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HatPattern {
    /// No hats.
    None,
    /// Open hat on every off-beat eighth (house).
    Offbeat,
    /// Closed hat on every eighth.
    Eighths,
    /// Closed hat on every sixteenth.
    Sixteenths,
}

/// Convenience constructor used by the catalog.
#[allow(clippy::too_many_arguments)]
pub(crate) fn section(
    bars: u32,
    role: SectionRole,
    energy: f32,
    drums: DrumPattern,
    hats: HatPattern,
    bass: bool,
    chords: bool,
    lead: bool,
) -> SectionSpec {
    SectionSpec {
        bars,
        role,
        energy,
        drums,
        hats,
        bass,
        chords,
        lead,
        crash: matches!(role, SectionRole::High),
        vocal: Vocal::None,
        part: None,
    }
}

#[cfg(test)]
mod length_tests {
    use crate::catalog::find;

    #[test]
    fn a_song_made_longer_keeps_its_intro_and_outro_and_reaches_the_length() {
        let spec = find("house_124_am").expect("house_124_am is in the catalog");
        let long = spec.at_length(240.0);
        assert_eq!(long.name, "house_124_am_240s");
        assert_eq!(long.sections.first(), spec.sections.first());
        assert_eq!(long.sections.last(), spec.sections.last());
        let bar_s = 4.0 * 60.0 / 124.0;
        let bars: u32 = long.sections.iter().map(|s| s.bars).sum();
        let len = f64::from(bars) * bar_s;
        assert!((240.0..240.0 + 64.0 * bar_s).contains(&len), "{len}");
        // Shorter than the song: unchanged.
        assert_eq!(spec.at_length(1.0).sections, spec.sections);
    }

    #[test]
    fn a_stop_is_digital_silence_and_the_clock_runs_on() {
        let mut spec = find("house_124_am").expect("house_124_am is in the catalog");
        let plain = crate::render(&spec);
        spec.stops.push(super::Stop {
            at_s: 20.0,
            length_s: 0.3,
        });
        let cut = crate::render(&spec);
        let sr = f64::from(spec.sample_rate_hz);
        let (a, b) = ((20.0 * sr) as usize, (20.3 * sr) as usize);
        assert!(cut.left[a..b].iter().all(|s| *s == 0.0));
        assert!(plain.left[a..b].iter().any(|s| *s != 0.0));
        assert_eq!(cut.truth.beats, plain.truth.beats);
        assert_eq!(cut.left.len(), plain.left.len());
    }
}

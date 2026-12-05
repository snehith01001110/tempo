//! Set-planning parameters. Not part of the analysis cache key.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ConfigError;
use super::check::{ensure, in_range};

/// Parameters for selection, transition planning, operator requests and skip.
///
/// The planner (M3) extends this section; the values here are the rules the brief states.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PlannerConfig {
    /// Beatmatching limits.
    pub tempo: TempoMatchConfig,
    /// Harmonic-mixing costs.
    pub key: KeyMatchConfig,
    /// Energy-arc rules.
    pub energy: EnergyConfig,
    /// Transition lengths and timing.
    pub transitions: TransitionConfig,
    /// Base cost and tonal overlap of each template.
    pub templates: TemplateCosts,
    /// Weights of the pair cost.
    pub selection: SelectionConfig,
    /// When analysis is trusted enough for beat-synced transitions.
    pub confidence: ConfidenceConfig,
    /// Look-ahead sequencing.
    pub sequencing: SequencingConfig,
    /// `play_next`, `play_soon` and `skip`.
    pub requests: RequestConfig,
    /// Master gain where more than two decks sound at once (M10 EN-04).
    pub staging: GainStagingConfig,
    /// Variety and pacing: what was just played, and the budget for moments (TX-03).
    pub variety: VarietyConfig,
    /// Audition: candidates rendered and measured before they play (TX-04).
    pub audition: AuditionConfig,
    /// Where a song is left and the next one entered (TX-05).
    pub points: PointsConfig,
    /// The mashup map and the mashup passage (TX-07).
    pub mashup: MashupConfig,
    /// Tease and recall (TX-08).
    pub tease: TeaseConfig,
    /// Loop-in (TX-08).
    pub loop_in: LoopInConfig,
    /// The big moments (TX-09): echo hold, reverb wash, roll, drop swap, double drop, reset.
    pub moments: MomentsConfig,
    /// What the style value (`variety.style`) moves, at style 0 and 1 (TX-10, ADR 0036).
    pub style: StyleConfig,
    /// Links between songs (TX-11, ADR 0036): small bonuses among clean candidates.
    pub links: LinksConfig,
}

/// Links between songs (TX-11, ADR 0036): what makes a choice clever. Each is a small bonus
/// taken off a candidate's step cost, the largest that applies, never more than `max_bonus`,
/// and only when the transition it would play is predicted clean (it fails no gate and is not
/// risky): clever never beats clean, and a linked song wins only over others within the bonus.
/// A sung line naming the next title is not offered: sung words were not built (AN-07, ADR
/// 0042).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LinksConfig {
    /// Offer links. Off, the planner chooses as before TX-11.
    pub enabled: bool,
    /// The most a link takes off a step's cost (a tenth of a step of energy away from the
    /// arc costs 0.04, the family penalty is 0.4).
    pub max_bonus: f64,
    /// Both titles share a word (AN-06's title words, less `dj_core::words::NOT_LINKING_EN`).
    pub title_word_bonus: f64,
    /// The same main artist twice in a row (`dj_core::words::main_artist`).
    pub double_bonus: f64,
    /// A double is offered at most once in this many transitions; artist separation keeps the
    /// rest apart.
    pub double_every: u32,
    /// Besides the candidate pool, this many of the playing artist's songs (best by the
    /// pre-score) are compared when a double is allowed; the pool itself is unchanged.
    pub double_candidates: u32,
    /// A third song in a row from one decade.
    pub era_bonus: f64,
    /// ... a decade holding at most this share of the library's songs with a year (a run from
    /// the decade most of the library is from is no run).
    pub era_max_share: f64,
    /// The incoming song one or two semitones above the outgoing one, both in one mode, as
    /// played (after any pitch shift).
    pub lift_bonus: f64,
    /// ... both keys at least this sure.
    pub lift_min_confidence: f32,
    /// After three songs that sound alike, one that sounds different.
    pub contrast_bonus: f64,
    /// Two neighbours sound alike when their sound characters (AN-06, scaled over the
    /// library) are at most this far apart: about the closest quarter of pairs (on one real
    /// library of 107 songs, the 25th percentile of pair distances was 0.97, the median 1.23).
    pub similar_max: f64,
    /// A song contrasts with the one playing from this distance on: about the farthest
    /// quarter (the 75th percentile there was 1.57).
    pub contrast_min: f64,
}

impl Default for LinksConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_bonus: 0.12,
            title_word_bonus: 0.12,
            double_bonus: 0.06,
            double_every: 12,
            double_candidates: 2,
            era_bonus: 0.04,
            era_max_share: 0.35,
            lift_bonus: 0.06,
            lift_min_confidence: 0.5,
            contrast_bonus: 0.06,
            similar_max: 1.0,
            contrast_min: 1.6,
        }
    }
}

impl LinksConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        for (v, field) in [
            (self.max_bonus, "planner.links.max_bonus"),
            (self.title_word_bonus, "planner.links.title_word_bonus"),
            (self.double_bonus, "planner.links.double_bonus"),
            (self.era_bonus, "planner.links.era_bonus"),
            (self.lift_bonus, "planner.links.lift_bonus"),
            (self.contrast_bonus, "planner.links.contrast_bonus"),
        ] {
            in_range(v, 0.0, 1.0, field)?;
        }
        in_range(
            f64::from(self.double_every),
            1.0,
            100.0,
            "planner.links.double_every",
        )?;
        in_range(
            f64::from(self.double_candidates),
            0.0,
            16.0,
            "planner.links.double_candidates",
        )?;
        in_range(self.era_max_share, 0.0, 1.0, "planner.links.era_max_share")?;
        in_range(
            f64::from(self.lift_min_confidence),
            0.0,
            1.0,
            "planner.links.lift_min_confidence",
        )?;
        in_range(self.similar_max, 0.0, 10.0, "planner.links.similar_max")?;
        in_range(self.contrast_min, 0.0, 10.0, "planner.links.contrast_min")?;
        ensure(
            self.similar_max < self.contrast_min,
            "planner.links.similar_max",
            "below contrast_min",
        )
    }
}

/// What the style value moves (TX-10, TR-13, ADR 0036). The style is one number from 0
/// (regular) to 1 (funky), `variety.style`. Each pair here is `[at style 0, at style 1]`; the
/// value at style 0.5 is the setting's own (named on each field), and between them the value
/// is linear in the style. [`PlannerConfig::styled`] applies them. A family's
/// `planner.templates.<family>.min_style` says from which style it is offered at all, and
/// its wow counts twice the style (`variety.wow_weight`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StyleConfig {
    /// How long a song plays at least once its entry is over, seconds
    /// (`points.min_play_s`): a regular set lets a song play out, a funky one moves on.
    pub min_play_s: [f64; 2],
    /// How many times its hook plays before a song may be left (`points.hooks_heard`;
    /// rounded).
    pub hooks_heard: [f64; 2],
    /// From which share of a song without a hook exits are looked for
    /// (`selection.exit_from_fraction`).
    pub exit_from_fraction: [f64; 2],
    /// The share of a song an exit aims to have played (`selection.play_share`).
    pub play_share: [f64; 2],
    /// The moment budget's share (`variety.moment_max_share`; the set scorecard's V4 bands are
    /// at most 1 in 8 at style 0, 1 in 6 to 1 in 3 at 0.5, 1 in 4 to 1 in 2 at 1). The
    /// budget's window grows to hold at least one moment.
    pub moment_max_share: [f64; 2],
    /// The largest pitch shift, semitones (`key.max_pitch_shift_semitones`; rounded).
    pub max_pitch_shift_semitones: [f64; 2],
    /// The fastest tempo ramp, a fraction of tempo per bar
    /// (`tempo.ramp_max_change_per_bar`).
    pub ramp_max_change_per_bar: [f64; 2],
    /// A wave's length in songs (`energy.wave_songs`).
    pub wave_songs: [f64; 2],
    /// A wave's height (`energy.wave_height`).
    pub wave_height: [f64; 2],
    /// A stem technique's worth (`variety.stems_bonus`).
    pub stems_bonus: [f64; 2],
    /// A family new to the spread window's worth (`variety.range_bonus`).
    pub range_bonus: [f64; 2],
    /// What a pair of mashup partners is worth in the song choice
    /// (`mashup.partner_bonus`).
    pub partner_bonus: [f64; 2],
}

impl Default for StyleConfig {
    fn default() -> Self {
        Self {
            min_play_s: [90.0, 40.0],
            hooks_heard: [3.0, 1.0],
            exit_from_fraction: [0.6, 0.4],
            play_share: [0.8, 0.4],
            moment_max_share: [0.125, 0.5],
            max_pitch_shift_semitones: [1.0, 2.0],
            ramp_max_change_per_bar: [0.004, 0.0075],
            wave_songs: [5.0, 3.0],
            wave_height: [0.05, 0.25],
            stems_bonus: [0.0, 0.3],
            range_bonus: [0.0, 0.1],
            partner_bonus: [0.0, 0.4],
        }
    }
}

impl StyleConfig {
    fn validate(&self) -> Result<(), ConfigError> {
        let pairs = [
            (self.min_play_s, 0.0, 600.0, "planner.style.min_play_s"),
            (self.hooks_heard, 0.0, 8.0, "planner.style.hooks_heard"),
            (
                self.exit_from_fraction,
                0.0,
                1.0,
                "planner.style.exit_from_fraction",
            ),
            (self.play_share, 0.0, 1.0, "planner.style.play_share"),
            (
                self.moment_max_share,
                0.0,
                1.0,
                "planner.style.moment_max_share",
            ),
            (
                self.max_pitch_shift_semitones,
                0.0,
                6.0,
                "planner.style.max_pitch_shift_semitones",
            ),
            (
                self.ramp_max_change_per_bar,
                0.0,
                0.1,
                "planner.style.ramp_max_change_per_bar",
            ),
            (self.wave_songs, 0.0, 16.0, "planner.style.wave_songs"),
            (self.wave_height, 0.0, 0.5, "planner.style.wave_height"),
            (self.stems_bonus, 0.0, 10.0, "planner.style.stems_bonus"),
            (self.range_bonus, 0.0, 10.0, "planner.style.range_bonus"),
            (self.partner_bonus, 0.0, 10.0, "planner.style.partner_bonus"),
        ];
        for (pair, lo, hi, field) in pairs {
            for v in pair {
                in_range(v, lo, hi, field)?;
            }
        }
        Ok(())
    }
}

/// `[at style 0, at style 1]` with `mid` at style 0.5, linear in between.
fn at_style(style: f64, ends: [f64; 2], mid: f64) -> f64 {
    let s = style.clamp(0.0, 1.0);
    if s <= 0.5 {
        ends[0] + (mid - ends[0]) * 2.0 * s
    } else {
        mid + (ends[1] - mid) * 2.0 * (s - 0.5)
    }
}

impl PlannerConfig {
    /// This configuration as the planner plays it at its style (`variety.style`, TX-10): each
    /// setting [`StyleConfig`] names takes its value at that style. At style 0.5 nothing
    /// changes. Apply it once, to the configuration as written.
    pub fn styled(&self) -> PlannerConfig {
        let s = self.variety.style.clamp(0.0, 1.0);
        let st = &self.style;
        let mut c = self.clone();
        c.points.min_play_s = at_style(s, st.min_play_s, self.points.min_play_s);
        c.points.hooks_heard = at_style(s, st.hooks_heard, f64::from(self.points.hooks_heard))
            .round()
            .max(0.0) as u32;
        c.selection.exit_from_fraction =
            at_style(s, st.exit_from_fraction, self.selection.exit_from_fraction);
        c.selection.play_share = at_style(s, st.play_share, self.selection.play_share);
        let share = at_style(s, st.moment_max_share, self.variety.moment_max_share);
        c.variety.moment_max_share = share;
        if share > 1e-9 {
            // The window holds at least one moment.
            let fits = (1.0 / share - 1e-9).ceil() as u32;
            c.variety.moment_window = self.variety.moment_window.max(fits);
        }
        c.key.max_pitch_shift_semitones = at_style(
            s,
            st.max_pitch_shift_semitones,
            f64::from(self.key.max_pitch_shift_semitones),
        )
        .round()
        .clamp(0.0, 12.0) as u8;
        c.tempo.ramp_max_change_per_bar = at_style(
            s,
            st.ramp_max_change_per_bar,
            self.tempo.ramp_max_change_per_bar,
        );
        c.energy.wave_songs = at_style(s, st.wave_songs, self.energy.wave_songs);
        c.energy.wave_height = at_style(s, st.wave_height, self.energy.wave_height);
        c.variety.stems_bonus = at_style(s, st.stems_bonus, self.variety.stems_bonus);
        c.variety.range_bonus = at_style(s, st.range_bonus, self.variety.range_bonus);
        c.mashup.partner_bonus = at_style(s, st.partner_bonus, self.mashup.partner_bonus);
        c
    }
}

/// The big moments (TX-09, ADR 0053): the across-the-gap alternatives to an echo-out, each
/// landing B on its downbeat. Planner parameters; what each family does is on its
/// `TemplateKind`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MomentsConfig {
    /// Offer the families. Off, the planner plays as before TX-09.
    pub enabled: bool,
    /// Echo hold: beats the frozen bar is held before B lands, tried in turn (one or two bars).
    pub hold_beats: Vec<u32>,
    /// Reverb wash: beats over which A's reverb send rises before B lands, tried in turn
    /// (2 to 4: the tail itself lasts the engine's decay).
    pub wash_beats: Vec<u32>,
    /// Reverb wash: A's send to the reverb at the pivot, 0..1.
    pub wash_send: f32,
    /// Reverb wash: A's fader at the pivot, eased down over the wash so dry and wet together
    /// hold the level, 0..1.
    pub wash_dry: f32,
    /// Roll: beats rolled before B lands, tried in turn (4: loops of 2, 1, ½, ½ beats; 8: 4,
    /// 2, 1, ½, ½).
    pub roll_beats: Vec<u32>,
    /// Roll: beats of silence before B lands, tried in turn (0 or 1). Only 0 by default: B
    /// rising out of a silent beat is a 30 dB or more rise, beyond S2's moment allowance
    /// (8 dB), so the prediction refuses the silent form wherever it is offered.
    pub roll_gap_beats: Vec<u32>,
    /// Roll: A's high-pass at the end of the roll, Hz (it rises from open over the roll).
    pub roll_highpass_hz: f32,
    /// Reset: beats the brake or spin-back takes, tried in turn (1 or 2).
    pub reset_beats: Vec<u32>,
    /// Reset: offered across a tempo gap larger than this (after half and double matching).
    /// At most one in `planner.variety.reset_window` transitions.
    pub reset_min_tempo_gap: f64,
    /// Reset: offered too where B's energy is at least this much under A's (0..1): the
    /// bottom of a wave.
    pub reset_min_energy_drop: f64,
    /// Reset: the spin-back's rate, source frames per output sample (negative: backwards).
    pub spin_back_rate: f32,
    /// Drop swap: the largest tempo gap (after half and double matching) between A's build
    /// and B's drop.
    pub drop_swap_max_gap: f64,
    /// Double drop: bars both drops play together, tried in turn (8 to 16).
    pub double_drop_bars: Vec<u32>,
    /// Double drop: the largest tempo gap; the two play beat-matched without a ramp.
    pub double_drop_max_gap: f64,
    /// Double drop: A's fader while the drops play together, linear (0.5 is −6 dB): B's drop
    /// lands at full and leads, A's sits under it without its bass.
    pub double_drop_level: f32,
    /// A strong entry without a hook or a drop: B's level over the 8 s from its entry within
    /// this of its body, LU (with drums after it).
    pub strong_entry_lu: f64,
    /// The riser plays only from this style on (the ticket: off below 0.5).
    pub riser_min_style: f64,
    /// The riser swells over this many beats of A before B lands.
    pub riser_beats: u32,
    /// The riser's top, dB under the outgoing song's body (normalized): at least 12 below the
    /// mix.
    pub riser_under_db: f64,
    /// The riser's band-pass centre at its start, Hz.
    pub riser_from_hz: f32,
    /// The riser's band-pass centre on the pivot, Hz.
    pub riser_to_hz: f32,
}

impl Default for MomentsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            hold_beats: vec![4, 8],
            wash_beats: vec![2, 4],
            wash_send: 1.0,
            wash_dry: 0.7,
            roll_beats: vec![4, 8],
            roll_gap_beats: vec![0],
            roll_highpass_hz: 400.0,
            reset_beats: vec![1, 2],
            reset_min_tempo_gap: 0.15,
            reset_min_energy_drop: 0.35,
            spin_back_rate: -3.0,
            drop_swap_max_gap: 0.08,
            double_drop_bars: vec![8, 16],
            double_drop_max_gap: 0.03,
            double_drop_level: 0.5,
            strong_entry_lu: 2.0,
            riser_min_style: 0.5,
            riser_beats: 16,
            riser_under_db: 15.0,
            riser_from_hz: 300.0,
            riser_to_hz: 8_000.0,
        }
    }
}

/// Tease and recall (TX-08, `TemplateKind::TeaseRecall`): B's hook teased under A, then the
/// real transition onto it. Planner parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TeaseConfig {
    /// Offer the family. Off, the planner plays as before TX-08.
    pub enabled: bool,
    /// Bars teased, tried in turn (each at most the hook's strongest bars, AN-04).
    pub bars: Vec<u32>,
    /// Bars of A between the tease's end and the real transition, tried in turn (16 to 32:
    /// long enough that the tease went away, short enough that it is remembered).
    pub gap_bars: Vec<u32>,
    /// The tease's fader, linear (0.5 is −6 dB): under A, not instead of it.
    pub level: f32,
    /// The tease comes in over this many beats from its first downbeat and leaves over the
    /// same before its end.
    pub fade_beats: f64,
    /// Length of the real transition, a blend with a bass swap, in beats.
    pub blend_beats: u32,
    /// Hook occurrences of B tried as the real entry, from the first.
    pub occurrences: u32,
    /// After the real entry, at least this much of B is left to play, seconds.
    pub remaining_s: f64,
}

impl Default for TeaseConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            bars: vec![4, 8],
            gap_bars: vec![16, 32],
            level: 0.5,
            fade_beats: 0.5,
            blend_beats: 32,
            occurrences: 2,
            remaining_s: 90.0,
        }
    }
}

/// Loop-in (TX-08, `TemplateKind::LoopIn`): a bar of B's beat looped under A, then released
/// into the song. Planner parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct LoopInConfig {
    /// Offer the family. Off, the planner plays as before TX-08.
    pub enabled: bool,
    /// Times the bar plays, tried in turn (4 to 8).
    pub passes: Vec<u32>,
    /// The loop's fader, linear, reached over its first bar (the whole bar, its low end cut).
    pub level: f32,
    /// The same with the incoming song's stems, when the loop is its drums alone (quieter
    /// than the whole bar, so they come up further).
    pub stems_level: f32,
    /// Master beats from the release over which A leaves.
    pub release_beats: u32,
    /// B's mix points tried as the looped bar, from its start: phrase starts with drums after.
    pub entries: u32,
}

impl Default for LoopInConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            passes: vec![4, 8],
            level: 0.6,
            stems_level: 1.0,
            release_beats: 8,
            entries: 2,
        }
    }
}

/// The mashup map and the mashup passage (TX-07, ADR 0035). The map compares one song's vocal
/// notes per beat with another song's bass-and-music notes per beat (both from the stems),
/// over passages that start on phrase boundaries, at every shift of the instrumental within
/// `max_shift_semitones`; the passage plays the best of them. Planner parameters: they never
/// key the analysis cache, but they key the stored map (a changed value computes it again).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct MashupConfig {
    /// Build the map and offer the passage. Off, the planner plays as before TX-07.
    pub enabled: bool,
    /// The largest tempo difference between the two songs, after folding at 2:1, as a share
    /// (the scorecard's stretch gate, S12: the vocal is never stretched more).
    pub max_stretch: f64,
    /// Up to this tempo difference a pair costs nothing for it; beyond, its score falls
    /// linearly by `stretch_score_cost` at `max_stretch`.
    pub preferred_stretch: f64,
    /// What a stretch at `max_stretch` takes off a passage's score.
    pub stretch_score_cost: f64,
    /// The largest shift of the instrumental's song, semitones (the vocal keeps its key).
    pub max_shift_semitones: u8,
    /// What each semitone of shift takes off a passage's score (a shifted song sounds less
    /// like itself).
    pub shift_score_cost: f64,
    /// Passage lengths tried, in the vocal's bars (16 to 64).
    pub passage_bars: Vec<u32>,
    /// A passage of the vocal's song counts as sung when its vocal sounds on at least this
    /// share of its beats (the stems' sounding share, at least half of each beat).
    pub sung_share: f64,
    /// A passage of the instrumental's song is at body level when its beats' mean loudness is
    /// within this of the song's body level, LU.
    pub body_tolerance_lu: f64,
    /// What the instrumental's own vocal takes off a passage's score, per share of its beats
    /// on which it sings (muted by its stem, a vocal leaves bleed; a passage without one is
    /// preferred).
    pub bleed_cost: f64,
    /// The outgoing song's passage starts at or after this share of its span (it has played
    /// most of itself).
    pub outgoing_from_fraction: f64,
    /// The incoming song's passage starts at or before this share of its span.
    pub incoming_until_fraction: f64,
    /// After the incoming song's passage, at least this much of it is left to play, seconds.
    pub incoming_remaining_s: f64,
    /// Passage starts tried per song and pair at most (evenly over its phrase starts): bounds
    /// the work per pair.
    pub max_starts: u32,
    /// A passage scoring under this is not offered: the notes do not fit. The score is a
    /// correlation of pitch classes per beat: on the fixtures a fitting pair scores 0.88, the
    /// same pair a semitone apart 0.87 after its shift, a pair a tritone apart 0.21; on a real
    /// library of 107 songs the median entry scores 0.22 and one in a hundred 0.51; the odds
    /// that an entry's keys are compatible (by the analysed keys, after its shift) are three
    /// times those of all pairs from 0.4, seven times from 0.5 (ADR 0035).
    pub min_score: f64,
    /// A passage scoring this or more makes its pair partners: selection prefers them by
    /// `partner_bonus`, and the passage earns its family's wow. Between `min_score` and this
    /// it may play, without either.
    pub partner_score: f64,
    /// Partners kept per song and role, best first.
    pub partners: u32,
    /// What selection takes off a candidate's pre-score when it is a partner of the song
    /// playing (TX-10 weighs it with the rest of selection).
    pub partner_bonus: f64,
    /// What each unit of score under 1 adds to a passage's cost.
    pub misfit_cost: f64,
    /// How far over the hole gate (S1) a passage's predicted hole may go before the
    /// prediction counts it as failing, LU (TX-10: the prediction ran 1.3 to 2.3 LU high on
    /// the fixture passages, TX-07; the audition measures every passage before it plays).
    pub hole_allowance_lu: f64,
}

impl Default for MashupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_stretch: 0.08,
            preferred_stretch: 0.05,
            stretch_score_cost: 0.05,
            max_shift_semitones: 2,
            shift_score_cost: 0.02,
            passage_bars: vec![16, 32],
            sung_share: 0.6,
            body_tolerance_lu: 3.0,
            bleed_cost: 0.15,
            outgoing_from_fraction: 0.4,
            incoming_until_fraction: 0.5,
            incoming_remaining_s: 60.0,
            max_starts: 12,
            min_score: 0.4,
            partner_score: 0.5,
            partners: 3,
            partner_bonus: 0.15,
            misfit_cost: 0.5,
            hole_allowance_lu: 1.0,
        }
    }
}

/// Where a song is left and the next one entered (TX-05, ADR 0050), as a DJ chooses: leave
/// after the hook has come round, where a vocal line has just ended, before a breakdown or at
/// the end of a drop's phrase, never inside a line unless the family echoes the vocal out;
/// enter on an intro with a beat or the top of a verse, and with a cut straight onto the hook
/// or a drop, even late in the song. The rules apply to a song whose analysis knows its hook or
/// its vocal lines; any other song is left and entered as before TX-05
/// (`selection.exit_from_fraction`, `selection.entry_until_fraction`).
///
/// Event scores are 0..1, like a point's level and position: a point's score is `event_share`
/// of its best event and the rest its level and position as before. They rank the points tried
/// and set the cue part of a transition's cost (`selection.cue_weight`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PointsConfig {
    /// Use the rules. Off, every song is left and entered as before TX-05.
    pub enabled: bool,
    /// The least a song plays alone before it may be left, seconds, at style 0.5
    /// (`planner.style.min_play_s` moves it). Counted from where the song's own entry transition ended.
    pub min_play_s: f64,
    /// How many times a song's hook plays after its entry before it may be left, at style 0.5
    /// (`planner.style.hooks_heard` moves it): a song often leaves after its second hook. Fewer when
    /// fewer are left after the entry; a song without a hook keeps `exit_from_fraction`.
    pub hooks_heard: u32,
    /// Share of a point's score that its events give, 0..1.
    pub event_share: f64,
    /// Exit score of the point where a hook ends (half as much up to a phrase later).
    pub after_hook: f64,
    /// Exit score of a point where a vocal line has just ended (within `line_ended_beats`)
    /// and none sings into the point.
    pub line_ended: f64,
    /// A line has just ended when it ended within this many beats before the point.
    pub line_ended_beats: f64,
    /// Exit score of the point a breakdown starts on: the song leaves as its energy would fall.
    pub before_breakdown: f64,
    /// Exit score of the end of a drop's phrase (a phrase after the drop, or the end of its
    /// section): the drop has been heard, and its energy carries the next song in.
    pub drop_phrase_end: f64,
    /// Entry score of an intro with a beat (an intro whose next four bars have drums).
    pub intro_with_beat: f64,
    /// Entry score of the top of a verse.
    pub verse_top: f64,
    /// A late entry on the hook or a drop (beyond `entry_until_fraction`, for a family that
    /// declares a moment) must leave at least this much of the song to play, seconds.
    pub late_entry_min_remaining_s: f64,
    /// Most late entries tried per pair.
    pub late_entries: u32,
    /// Misfit: a beat-matched blend, an echo-out or a cut into an entry with no drums in its
    /// first four bars (nothing to match or to land on).
    pub entry_without_drums: f64,
    /// Misfit: a beat-matched blend from an exit with no drums in the two bars before it.
    pub exit_without_drums: f64,
    /// Misfit: a blend into an entry with something pitched in its first four bars, times how
    /// unsure the lesser of the two keys is (1 minus its confidence) and the family's tonal
    /// overlap.
    pub pitched_entry_unsure_key: f64,
    /// Misfit: a blend into the very start of a song that opens with a voice (intro kind
    /// `vocal_first`), whose singing would meet the outgoing song's.
    pub vocal_first_blend: f64,
    /// Misfit: an overlap that runs into the outgoing song's recorded fade-out or quiet outro
    /// (its ending kind), where it sags under the incoming one.
    pub overlap_into_ending: f64,
}

impl Default for PointsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_play_s: 60.0,
            hooks_heard: 2,
            event_share: 0.4,
            after_hook: 1.0,
            line_ended: 0.8,
            line_ended_beats: 4.0,
            before_breakdown: 0.6,
            drop_phrase_end: 0.8,
            intro_with_beat: 0.8,
            verse_top: 0.6,
            late_entry_min_remaining_s: 90.0,
            late_entries: 3,
            entry_without_drums: 0.15,
            exit_without_drums: 0.1,
            pitched_entry_unsure_key: 0.1,
            vocal_first_blend: 0.2,
            overlap_into_ending: 0.15,
        }
    }
}

/// Audition (TX-04, ADR 0034): before a transition plays, its best candidates are rendered
/// through the offline engine and measured with the audit's own scorecard; a candidate that
/// fails a gate is repaired (a fixed list of changes, each another of the planner's own
/// options for the pair) or rejected. The planner stays pure: the measurements come back to
/// it as inputs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AuditionConfig {
    /// Audition at all. Off, every transition plays as predicted (as before TX-04).
    pub enabled: bool,
    /// Candidates per transition: the planner's choice first, then its next options into the
    /// same song.
    pub candidates: u32,
    /// Rounds of repair per candidate that fails a gate.
    pub repair_rounds: u32,
    /// Renders per transition at most (candidates and repairs together); the work is bounded
    /// by count, so an offline set is the same every time.
    pub max_renders: u32,
    /// CPU budget per transition in the live process, seconds: past it, the candidates not
    /// yet rendered are left and the best so far (or the prediction) plays.
    pub budget_s: f64,
    /// Candidates a skip auditions.
    pub skip_candidates: u32,
    /// How long a skip may wait for its audition, seconds; then it plays as predicted.
    pub skip_deadline_s: f64,
}

impl Default for AuditionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            candidates: 4,
            repair_rounds: 2,
            max_renders: 8,
            budget_s: 6.0,
            skip_candidates: 2,
            skip_deadline_s: 2.0,
        }
    }
}

/// Compile-time gain staging (M10 EN-04): where more than two decks sound at once (a tease, a
/// double drop), the master gain comes down by what their predicted levels add up to, so the
/// limiter is not left holding the mix down. Two-deck transitions are never staged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GainStagingConfig {
    /// How far the decks' predicted sum may exceed the loudest of them before the master comes
    /// down, dB. Two equal decks add 3 dB, which a two-deck blend already plays at.
    pub allowance_db: f32,
    /// How long before it is needed the gain is down, seconds (the predicted levels are 3 s
    /// averages; a hit can come before them).
    pub attack_s: f64,
    /// How fast the gain comes back up once fewer decks sound, dB per second.
    pub release_db_per_s: f32,
    /// How often the levels are predicted, seconds.
    pub step_s: f64,
    /// The level counted for a track without a loudness curve, LUFS.
    pub unknown_lufs: f32,
}

impl Default for GainStagingConfig {
    fn default() -> Self {
        Self {
            allowance_db: 3.0,
            attack_s: 0.5,
            release_db_per_s: 6.0,
            step_s: 0.1,
            unknown_lufs: -14.0,
        }
    }
}

impl PlannerConfig {
    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        let te = &self.tease;
        for &b in &te.bars {
            in_range(f64::from(b), 1.0, 16.0, "planner.tease.bars")?;
        }
        for &g in &te.gap_bars {
            in_range(f64::from(g), 4.0, 64.0, "planner.tease.gap_bars")?;
        }
        in_range(f64::from(te.level), 0.0, 1.0, "planner.tease.level")?;
        in_range(te.fade_beats, 0.0, 4.0, "planner.tease.fade_beats")?;
        in_range(
            f64::from(te.blend_beats),
            8.0,
            64.0,
            "planner.tease.blend_beats",
        )?;
        in_range(
            f64::from(te.occurrences),
            1.0,
            8.0,
            "planner.tease.occurrences",
        )?;
        in_range(te.remaining_s, 0.0, 600.0, "planner.tease.remaining_s")?;
        let li = &self.loop_in;
        for &p in &li.passes {
            in_range(f64::from(p), 2.0, 16.0, "planner.loop_in.passes")?;
        }
        in_range(f64::from(li.level), 0.0, 1.0, "planner.loop_in.level")?;
        in_range(
            f64::from(li.stems_level),
            0.0,
            1.0,
            "planner.loop_in.stems_level",
        )?;
        in_range(
            f64::from(li.release_beats),
            4.0,
            32.0,
            "planner.loop_in.release_beats",
        )?;
        in_range(f64::from(li.entries), 1.0, 8.0, "planner.loop_in.entries")?;
        in_range(
            f64::from(self.variety.reset_window),
            1.0,
            32.0,
            "planner.variety.reset_window",
        )?;
        let mo = &self.moments;
        for &b in &mo.hold_beats {
            in_range(f64::from(b), 1.0, 16.0, "planner.moments.hold_beats")?;
        }
        for &b in &mo.wash_beats {
            in_range(f64::from(b), 1.0, 16.0, "planner.moments.wash_beats")?;
        }
        in_range(
            f64::from(mo.wash_send),
            0.0,
            1.0,
            "planner.moments.wash_send",
        )?;
        in_range(f64::from(mo.wash_dry), 0.0, 1.0, "planner.moments.wash_dry")?;
        for &b in &mo.roll_beats {
            ensure(b == 4 || b == 8, "planner.moments.roll_beats", "4 or 8")?;
        }
        for &b in &mo.roll_gap_beats {
            in_range(f64::from(b), 0.0, 1.0, "planner.moments.roll_gap_beats")?;
        }
        in_range(
            f64::from(mo.roll_highpass_hz),
            20.0,
            2_000.0,
            "planner.moments.roll_highpass_hz",
        )?;
        for &b in &mo.reset_beats {
            in_range(f64::from(b), 1.0, 4.0, "planner.moments.reset_beats")?;
        }
        in_range(
            mo.reset_min_tempo_gap,
            0.0,
            1.0,
            "planner.moments.reset_min_tempo_gap",
        )?;
        in_range(
            mo.reset_min_energy_drop,
            0.0,
            1.0,
            "planner.moments.reset_min_energy_drop",
        )?;
        in_range(
            f64::from(mo.spin_back_rate),
            -4.0,
            -1.0,
            "planner.moments.spin_back_rate",
        )?;
        in_range(
            mo.drop_swap_max_gap,
            0.0,
            0.2,
            "planner.moments.drop_swap_max_gap",
        )?;
        for &b in &mo.double_drop_bars {
            in_range(f64::from(b), 4.0, 32.0, "planner.moments.double_drop_bars")?;
        }
        in_range(
            mo.double_drop_max_gap,
            0.0,
            0.1,
            "planner.moments.double_drop_max_gap",
        )?;
        in_range(
            f64::from(mo.double_drop_level),
            0.3,
            1.0,
            "planner.moments.double_drop_level",
        )?;
        in_range(
            mo.strong_entry_lu,
            0.0,
            10.0,
            "planner.moments.strong_entry_lu",
        )?;
        in_range(
            mo.riser_min_style,
            0.0,
            1.0,
            "planner.moments.riser_min_style",
        )?;
        in_range(
            f64::from(mo.riser_beats),
            4.0,
            64.0,
            "planner.moments.riser_beats",
        )?;
        in_range(
            mo.riser_under_db,
            12.0,
            60.0,
            "planner.moments.riser_under_db",
        )?;
        in_range(
            f64::from(mo.riser_from_hz),
            20.0,
            20_000.0,
            "planner.moments.riser_from_hz",
        )?;
        in_range(
            f64::from(mo.riser_to_hz),
            f64::from(mo.riser_from_hz),
            20_000.0,
            "planner.moments.riser_to_hz",
        )?;
        let mu = &self.mashup;
        in_range(mu.max_stretch, 0.0, 0.2, "planner.mashup.max_stretch")?;
        in_range(
            mu.preferred_stretch,
            0.0,
            mu.max_stretch,
            "planner.mashup.preferred_stretch",
        )?;
        in_range(
            mu.stretch_score_cost,
            0.0,
            1.0,
            "planner.mashup.stretch_score_cost",
        )?;
        in_range(
            f64::from(mu.max_shift_semitones),
            0.0,
            6.0,
            "planner.mashup.max_shift_semitones",
        )?;
        in_range(
            mu.shift_score_cost,
            0.0,
            1.0,
            "planner.mashup.shift_score_cost",
        )?;
        ensure(
            !mu.passage_bars.is_empty() && mu.passage_bars.iter().all(|&b| (16..=64).contains(&b)),
            "planner.mashup.passage_bars",
            "one or more lengths of 16 to 64 bars",
        )?;
        in_range(mu.sung_share, 0.0, 1.0, "planner.mashup.sung_share")?;
        in_range(
            mu.body_tolerance_lu,
            0.0,
            20.0,
            "planner.mashup.body_tolerance_lu",
        )?;
        in_range(mu.bleed_cost, 0.0, 1.0, "planner.mashup.bleed_cost")?;
        in_range(
            mu.outgoing_from_fraction,
            0.0,
            1.0,
            "planner.mashup.outgoing_from_fraction",
        )?;
        in_range(
            mu.incoming_until_fraction,
            0.0,
            1.0,
            "planner.mashup.incoming_until_fraction",
        )?;
        in_range(
            mu.incoming_remaining_s,
            0.0,
            600.0,
            "planner.mashup.incoming_remaining_s",
        )?;
        in_range(
            f64::from(mu.max_starts),
            1.0,
            64.0,
            "planner.mashup.max_starts",
        )?;
        in_range(mu.min_score, 0.0, 1.0, "planner.mashup.min_score")?;
        in_range(
            mu.partner_score,
            mu.min_score,
            1.0,
            "planner.mashup.partner_score",
        )?;
        in_range(f64::from(mu.partners), 1.0, 16.0, "planner.mashup.partners")?;
        in_range(mu.partner_bonus, 0.0, 2.0, "planner.mashup.partner_bonus")?;
        in_range(mu.misfit_cost, 0.0, 4.0, "planner.mashup.misfit_cost")?;
        in_range(
            mu.hole_allowance_lu,
            0.0,
            3.0,
            "planner.mashup.hole_allowance_lu",
        )?;
        let au = &self.audition;
        in_range(
            f64::from(au.candidates),
            1.0,
            16.0,
            "planner.audition.candidates",
        )?;
        in_range(
            f64::from(au.repair_rounds),
            0.0,
            4.0,
            "planner.audition.repair_rounds",
        )?;
        in_range(
            f64::from(au.max_renders),
            1.0,
            64.0,
            "planner.audition.max_renders",
        )?;
        in_range(au.budget_s, 0.1, 120.0, "planner.audition.budget_s")?;
        in_range(
            f64::from(au.skip_candidates),
            1.0,
            16.0,
            "planner.audition.skip_candidates",
        )?;
        in_range(
            au.skip_deadline_s,
            0.1,
            30.0,
            "planner.audition.skip_deadline_s",
        )?;
        let g = &self.staging;
        in_range(
            f64::from(g.allowance_db),
            0.0,
            12.0,
            "planner.staging.allowance_db",
        )?;
        in_range(g.attack_s, 0.0, 5.0, "planner.staging.attack_s")?;
        in_range(
            f64::from(g.release_db_per_s),
            0.5,
            60.0,
            "planner.staging.release_db_per_s",
        )?;
        in_range(g.step_s, 0.01, 1.0, "planner.staging.step_s")?;
        in_range(
            f64::from(g.unknown_lufs),
            -40.0,
            0.0,
            "planner.staging.unknown_lufs",
        )?;
        let t = &self.tempo;
        in_range(t.sync_freely_max, 0.0, 0.5, "planner.tempo.sync_freely_max")?;
        in_range(
            t.sync_with_ramp_max,
            0.0,
            0.5,
            "planner.tempo.sync_with_ramp_max",
        )?;
        ensure(
            t.sync_freely_max <= t.sync_with_ramp_max,
            "planner.tempo.sync_freely_max",
            "must not exceed sync_with_ramp_max",
        )?;
        ensure(
            t.stretch_max_with_vocal >= t.sync_freely_max
                && t.stretch_max_with_vocal <= t.sync_with_ramp_max,
            "planner.tempo.stretch_max_with_vocal",
            "must lie between sync_freely_max and sync_with_ramp_max",
        )?;
        in_range(
            t.ramp_max_change_per_bar,
            0.0001,
            0.05,
            "planner.tempo.ramp_max_change_per_bar",
        )?;
        let k = &self.key;
        ensure(
            k.max_pitch_shift_semitones <= 2,
            "planner.key.max_pitch_shift_semitones",
            "must be at most 2",
        )?;
        for (value, field) in [
            (k.cost_same, "planner.key.cost_same"),
            (k.cost_adjacent, "planner.key.cost_adjacent"),
            (k.cost_relative, "planner.key.cost_relative"),
            (k.cost_clash, "planner.key.cost_clash"),
            (k.cost_unsure, "planner.key.cost_unsure"),
            (k.pitch_shift_penalty, "planner.key.pitch_shift_penalty"),
        ] {
            in_range(value, 0.0, 1.0, field)?;
        }
        in_range(
            self.energy.max_drop_without_arc,
            0.0,
            1.0,
            "planner.energy.max_drop_without_arc",
        )?;
        ensure(
            !self.energy.arc.is_empty()
                && self.energy.arc.windows(2).all(|w| w[0].at < w[1].at)
                && self
                    .energy
                    .arc
                    .iter()
                    .all(|p| (0.0..=1.0).contains(&p.at) && (0.0..=1.0).contains(&p.energy)),
            "planner.energy.arc",
            "needs points with increasing `at` in 0..=1 and energy in 0..=1",
        )?;
        let tr = &self.transitions;
        ensure(
            !tr.blend_lengths_beats.is_empty() && tr.blend_lengths_beats.iter().all(|&b| b > 0),
            "planner.transitions.blend_lengths_beats",
            "must list at least one positive length",
        )?;
        ensure(
            tr.quick_blend_min_beats > 0 && tr.quick_blend_min_beats <= tr.quick_blend_max_beats,
            "planner.transitions.quick_blend_min_beats",
            "must be positive and at most quick_blend_max_beats",
        )?;
        in_range(
            tr.bass_swap_beats,
            0.0,
            8.0,
            "planner.transitions.bass_swap_beats",
        )?;
        ensure(
            tr.cut_crossfade_min_ms > 0.0 && tr.cut_crossfade_min_ms <= tr.cut_crossfade_max_ms,
            "planner.transitions.cut_crossfade_min_ms",
            "must be positive and at most cut_crossfade_max_ms",
        )?;
        ensure(
            tr.phrase_bars >= 1,
            "planner.transitions.phrase_bars",
            "must be at least 1",
        )?;
        ensure(
            tr.cue_candidates >= 1 && tr.mix_point_candidates >= 1,
            "planner.transitions.cue_candidates",
            "must be at least 1",
        )?;
        in_range(
            f64::from(tr.blend_incoming_level),
            0.0,
            1.0,
            "planner.transitions.blend_incoming_level",
        )?;
        in_range(
            tr.echo_delay_beats,
            0.125,
            4.0,
            "planner.transitions.echo_delay_beats",
        )?;
        in_range(
            f64::from(tr.echo_feedback),
            0.0,
            0.9,
            "planner.transitions.echo_feedback",
        )?;
        in_range(
            f64::from(tr.echo_send),
            0.0,
            1.0,
            "planner.transitions.echo_send",
        )?;
        ensure(
            tr.echo_build_beats >= 1 && tr.express_echo_build_beats >= 1,
            "planner.transitions.echo_build_beats",
            "echo_build_beats and express_echo_build_beats must be at least 1",
        )?;
        in_range(tr.echo_tail_s, 0.5, 8.0, "planner.transitions.echo_tail_s")?;
        ensure(
            tr.filter_fade_min_beats >= 4 && tr.filter_fade_min_beats <= tr.filter_fade_max_beats,
            "planner.transitions.filter_fade_min_beats",
            "must be at least 4 and at most filter_fade_max_beats",
        )?;
        in_range(
            f64::from(tr.filter_closed_hz),
            50.0,
            5_000.0,
            "planner.transitions.filter_closed_hz",
        )?;
        in_range(
            tr.filter_fade_max_dip_lu,
            0.0,
            12.0,
            "planner.transitions.filter_fade_max_dip_lu",
        )?;
        in_range(
            f64::from(tr.quick_blend_hpf_hz),
            100.0,
            5_000.0,
            "planner.transitions.quick_blend_hpf_hz",
        )?;
        in_range(
            tr.plain_crossfade_s,
            1.0,
            30.0,
            "planner.transitions.plain_crossfade_s",
        )?;
        in_range(
            tr.express_crossfade_s,
            0.5,
            tr.plain_crossfade_s,
            "planner.transitions.express_crossfade_s",
        )?;
        ensure(
            !tr.bass_swap_points.is_empty(),
            "planner.transitions.bass_swap_points",
            "must list at least one swap point",
        )?;
        ensure(
            !tr.echo_delays_beats.is_empty()
                && tr
                    .echo_delays_beats
                    .iter()
                    .all(|d| (0.125..=4.0).contains(d)),
            "planner.transitions.echo_delays_beats",
            "must list at least one delay within 0.125..=4 beats",
        )?;
        ensure(
            !tr.echo_tail_bars.is_empty()
                && tr.echo_tail_bars.iter().all(|&b| (1..=4).contains(&b)),
            "planner.transitions.echo_tail_bars",
            "must list at least one tail within 1..=4 bars",
        )?;
        in_range(
            tr.echo_tail_decay_db,
            6.0,
            60.0,
            "planner.transitions.echo_tail_decay_db",
        )?;
        ensure(
            !tr.filter_sweeps.is_empty(),
            "planner.transitions.filter_sweeps",
            "must list at least one sweep",
        )?;
        ensure(
            !tr.filter_resonances.is_empty()
                && tr.filter_resonances.iter().all(|q| (0.5..=4.0).contains(q)),
            "planner.transitions.filter_resonances",
            "must list at least one Q within 0.5..=4",
        )?;
        ensure(
            !tr.cut_gap_beats.is_empty() && tr.cut_gap_beats.iter().all(|&g| g <= 2),
            "planner.transitions.cut_gap_beats",
            "must list at least one gap of at most 2 beats",
        )?;
        ensure(
            tr.express_blend_beats >= 4,
            "planner.transitions.express_blend_beats",
            "must be at least 4",
        )?;
        for (cost, field) in self.templates.iter() {
            in_range(cost.base, 0.0, 10.0, field)?;
            in_range(cost.tonal_overlap, 0.0, 1.0, field)?;
            in_range(cost.wow, 0.0, 1.0, field)?;
            in_range(cost.min_style, 0.0, 1.0, field)?;
        }
        let sel = &self.selection;
        for (value, field) in [
            (sel.tempo_weight, "planner.selection.tempo_weight"),
            (sel.key_weight, "planner.selection.key_weight"),
            (sel.energy_weight, "planner.selection.energy_weight"),
            (sel.cue_weight, "planner.selection.cue_weight"),
            (
                sel.body_overlap_penalty,
                "planner.selection.body_overlap_penalty",
            ),
            (
                sel.vocal_overlap_penalty,
                "planner.selection.vocal_overlap_penalty",
            ),
            (sel.level_weight, "planner.selection.level_weight"),
            (
                sel.level_tolerance_lu,
                "planner.selection.level_tolerance_lu",
            ),
            (sel.hole_weight, "planner.selection.hole_weight"),
            (sel.hole_tolerance_lu, "planner.selection.hole_tolerance_lu"),
            (sel.jump_weight, "planner.selection.jump_weight"),
            (sel.jump_tolerance_db, "planner.selection.jump_tolerance_db"),
            (
                sel.drop_jump_tolerance_db,
                "planner.selection.drop_jump_tolerance_db",
            ),
            (sel.bass_clash_weight, "planner.selection.bass_clash_weight"),
            (
                sel.bass_clash_tolerance_beats,
                "planner.selection.bass_clash_tolerance_beats",
            ),
            (
                sel.bass_clash_max_beats,
                "planner.selection.bass_clash_max_beats",
            ),
            (
                sel.predicted_gate_cost,
                "planner.selection.predicted_gate_cost",
            ),
            (sel.key_clash_max_s, "planner.selection.key_clash_max_s"),
            (
                sel.vocal_clash_max_bars,
                "planner.selection.vocal_clash_max_bars",
            ),
            (sel.level_step_weight, "planner.selection.level_step_weight"),
            (
                sel.level_step_tolerance_lu,
                "planner.selection.level_step_tolerance_lu",
            ),
            (
                sel.impact_first_bar_lu,
                "planner.selection.impact_first_bar_lu",
            ),
            (sel.impact_bass_db, "planner.selection.impact_bass_db"),
            (sel.hole_gate_lu, "planner.selection.hole_gate_lu"),
            (sel.jump_gate_db, "planner.selection.jump_gate_db"),
            (sel.drop_jump_gate_db, "planner.selection.drop_jump_gate_db"),
            (sel.gate_margin, "planner.selection.gate_margin"),
            (sel.impact_margin, "planner.selection.impact_margin"),
        ] {
            in_range(value, 0.0, 10.0, field)?;
        }
        for (value, field) in [
            (
                sel.exit_from_fraction,
                "planner.selection.exit_from_fraction",
            ),
            (
                sel.entry_until_fraction,
                "planner.selection.entry_until_fraction",
            ),
        ] {
            in_range(value, 0.0, 1.0, field)?;
        }
        in_range(
            f64::from(sel.vocal_activity_threshold),
            0.0,
            1.0,
            "planner.selection.vocal_activity_threshold",
        )?;
        in_range(
            f64::from(self.confidence.min_grid_stability_for_sync),
            0.0,
            1.0,
            "planner.confidence.min_grid_stability_for_sync",
        )?;
        in_range(
            f64::from(self.confidence.min_meter_confidence_for_sync),
            0.0,
            1.0,
            "planner.confidence.min_meter_confidence_for_sync",
        )?;
        let s = &self.sequencing;
        ensure(
            s.beam_width >= 1
                && s.lookahead_tracks >= 1
                && s.candidate_pool >= 1
                && (0.0..=1.0).contains(&s.min_track_fraction)
                && s.min_track_max_s >= 0.0,
            "planner.sequencing.beam_width",
            "beam_width, lookahead_tracks and candidate_pool at least 1, min_track_fraction within 0..=1",
        )?;
        let v = &self.variety;
        for (value, field) in [
            (v.style, "planner.variety.style"),
            (v.recency_decay, "planner.variety.recency_decay"),
            (v.moment_max_share, "planner.variety.moment_max_share"),
            (v.spread_share, "planner.variety.spread_share"),
        ] {
            in_range(value, 0.0, 1.0, field)?;
        }
        for (value, field) in [
            (v.family_penalty, "planner.variety.family_penalty"),
            (v.run_penalty, "planner.variety.run_penalty"),
            (v.variant_margin, "planner.variety.variant_margin"),
            (
                v.moment_over_budget_cost,
                "planner.variety.moment_over_budget_cost",
            ),
            (v.wow_weight, "planner.variety.wow_weight"),
            (v.choice_margin, "planner.variety.choice_margin"),
            (v.safety_margin, "planner.variety.safety_margin"),
            (v.stems_bonus, "planner.variety.stems_bonus"),
            (v.spread_penalty, "planner.variety.spread_penalty"),
            (v.range_bonus, "planner.variety.range_bonus"),
        ] {
            in_range(value, 0.0, 10.0, field)?;
        }
        ensure(
            v.window >= 1 && v.moment_window >= 1 && (1..=64).contains(&v.spread_window),
            "planner.variety.window",
            "window and moment_window must be at least 1, spread_window within 1..=64",
        )?;
        self.style.validate()?;
        self.links.validate()?;
        let e = &self.energy;
        in_range(e.wave_songs, 0.0, 16.0, "planner.energy.wave_songs")?;
        in_range(e.wave_height, 0.0, 0.5, "planner.energy.wave_height")?;
        in_range(
            self.selection.play_share,
            0.0,
            1.0,
            "planner.selection.play_share",
        )?;
        in_range(
            self.selection.play_share_tolerance,
            0.01,
            1.0,
            "planner.selection.play_share_tolerance",
        )?;
        let pt = &self.points;
        for (value, field) in [
            (pt.event_share, "planner.points.event_share"),
            (pt.after_hook, "planner.points.after_hook"),
            (pt.line_ended, "planner.points.line_ended"),
            (pt.before_breakdown, "planner.points.before_breakdown"),
            (pt.drop_phrase_end, "planner.points.drop_phrase_end"),
            (pt.intro_with_beat, "planner.points.intro_with_beat"),
            (pt.verse_top, "planner.points.verse_top"),
        ] {
            in_range(value, 0.0, 1.0, field)?;
        }
        for (value, field) in [
            (pt.entry_without_drums, "planner.points.entry_without_drums"),
            (pt.exit_without_drums, "planner.points.exit_without_drums"),
            (
                pt.pitched_entry_unsure_key,
                "planner.points.pitched_entry_unsure_key",
            ),
            (pt.vocal_first_blend, "planner.points.vocal_first_blend"),
            (pt.overlap_into_ending, "planner.points.overlap_into_ending"),
            (pt.line_ended_beats, "planner.points.line_ended_beats"),
        ] {
            in_range(value, 0.0, 10.0, field)?;
        }
        in_range(pt.min_play_s, 0.0, 600.0, "planner.points.min_play_s")?;
        in_range(
            pt.late_entry_min_remaining_s,
            0.0,
            600.0,
            "planner.points.late_entry_min_remaining_s",
        )?;
        in_range(
            f64::from(pt.hooks_heard),
            0.0,
            8.0,
            "planner.points.hooks_heard",
        )?;
        in_range(
            f64::from(pt.late_entries),
            0.0,
            16.0,
            "planner.points.late_entries",
        )?;
        let r = &self.requests;
        ensure(
            r.skip_max_wait_s > 0.0
                && r.skip_max_wait_s <= 600.0
                && r.skip_min_stay_s >= 0.0
                && r.skip_compress_min_beats > 0
                && r.skip_compress_min_beats <= r.skip_compress_max_beats,
            "planner.requests.skip_compress_min_beats",
            "skip_max_wait_s within 0..=600, skip_min_stay_s at least 0, and compress beats \
             positive with min at most max",
        )?;
        ensure(
            r.play_soon_default_within >= 1,
            "planner.requests.play_soon_default_within",
            "must be at least 1",
        )?;
        in_range(
            r.play_soon_bridge_margin,
            0.0,
            1.0,
            "planner.requests.play_soon_bridge_margin",
        )?;
        Ok(())
    }
}

/// Beatmatching limits. Tempo gaps are relative (`|a − b| / a`) after choosing the best of 1×,
/// 2× and ½×.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TempoMatchConfig {
    /// Gaps up to this are beat-synced freely (about 86% of real DJ adjustments are under 5%).
    pub sync_freely_max: f64,
    /// Gaps up to this are beat-synced with a gradual tempo ramp; larger gaps are never
    /// beatmatched and use an unsynced template.
    pub sync_with_ramp_max: f64,
    /// Fastest tempo ramp, as a fraction of tempo per bar.
    pub ramp_max_change_per_bar: f64,
    /// The most a synced technique may stretch either song while a vocal may be audible
    /// (known to sing, or unknown), as a fraction of tempo: the scorecard's S12 gate (8 %).
    /// Up to `sync_with_ramp_max` only where both songs are known not to sing (TX-01).
    pub stretch_max_with_vocal: f64,
    /// Consider half-time and double-time equivalence (85 ↔ 170 BPM) before the gap test.
    pub consider_half_double: bool,
}

impl Default for TempoMatchConfig {
    fn default() -> Self {
        Self {
            sync_freely_max: 0.05,
            sync_with_ramp_max: 0.10,
            ramp_max_change_per_bar: 0.005,
            stretch_max_with_vocal: 0.08,
            consider_half_double: true,
        }
    }
}

/// Harmonic-mixing costs, each in 0..1, scaled by key confidence and by how much tonal content
/// overlaps in the chosen transition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct KeyMatchConfig {
    /// The same key.
    pub cost_same: f64,
    /// One step apart on the circle of fifths, same mode.
    pub cost_adjacent: f64,
    /// Same number, other letter (relative major/minor).
    pub cost_relative: f64,
    /// Any other pair.
    pub cost_clash: f64,
    /// A pair whose keys are unsure, weighed against the cost of their relation by the lower
    /// confidence. Below the clash cost (most unsure pairs do not clash audibly) but above an
    /// adjacent key: an unsure key is a risk, not a free pass.
    pub cost_unsure: f64,
    /// Largest pitch shift used to fix a key clash, in semitones.
    pub max_pitch_shift_semitones: u8,
    /// Extra cost of using a pitch shift at all (rare in real DJ practice).
    pub pitch_shift_penalty: f64,
}

impl Default for KeyMatchConfig {
    fn default() -> Self {
        Self {
            cost_same: 0.0,
            cost_adjacent: 0.15,
            cost_relative: 0.2,
            cost_clash: 1.0,
            cost_unsure: 0.4,
            max_pitch_shift_semitones: 1,
            pitch_shift_penalty: 0.3,
        }
    }
}

/// Energy-arc rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EnergyConfig {
    /// Largest energy drop (0..1 scale) between consecutive tracks that the arc does not ask for.
    pub max_drop_without_arc: f64,
    /// Target track energy over the set: piecewise linear in set position (0 = first track,
    /// 1 = last). The default warms up, builds to a peak late in the set and eases off at the
    /// end. The waves ride on it.
    pub arc: Vec<ArcPoint>,
    /// Energy moves in waves of a few songs over the arc (TX-10): rise, peak, release. A wave's
    /// length in songs, at style 0.5 (`planner.style.wave_songs` moves it).
    pub wave_songs: f64,
    /// How far a wave's peak sits above the arc, and its trough below, 0..1 of energy, at
    /// style 0.5 (`planner.style.wave_height`).
    pub wave_height: f64,
}

impl Default for EnergyConfig {
    fn default() -> Self {
        Self {
            max_drop_without_arc: 0.2,
            arc: vec![
                ArcPoint {
                    at: 0.0,
                    energy: 0.4,
                },
                ArcPoint {
                    at: 0.7,
                    energy: 0.85,
                },
                ArcPoint {
                    at: 0.9,
                    energy: 0.9,
                },
                ArcPoint {
                    at: 1.0,
                    energy: 0.7,
                },
            ],
            wave_songs: 4.0,
            wave_height: 0.15,
        }
    }
}

/// A point of the energy arc.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ArcPoint {
    /// Set position, 0..1.
    pub at: f64,
    /// Target track energy there, 0..1.
    pub energy: f64,
}

impl EnergyConfig {
    /// Target energy at set position `at` (0..1).
    pub fn target(&self, at: f64) -> f64 {
        let at = at.clamp(0.0, 1.0);
        let Some(first) = self.arc.first() else {
            return 0.5;
        };
        if at <= first.at {
            return first.energy;
        }
        for w in self.arc.windows(2) {
            if at <= w[1].at {
                let x = (at - w[0].at) / (w[1].at - w[0].at).max(1e-9);
                return w[0].energy + (w[1].energy - w[0].energy) * x;
            }
        }
        self.arc.last().map_or(0.5, |p| p.energy)
    }

    /// The wave at song `position` of the set (0 = the opening song), −`wave_height` at a
    /// wave's start, rising to +`wave_height` half a wave later, then released (TX-10).
    pub fn wave(&self, position: usize) -> f64 {
        if self.wave_songs < 1.0 || self.wave_height <= 0.0 {
            return 0.0;
        }
        let phase = (position as f64 / self.wave_songs).fract();
        -self.wave_height * (std::f64::consts::TAU * phase).cos()
    }

    /// Target energy of the song at `position` in a set of `set_length` songs: the arc there
    /// plus the wave, within 0..1.
    pub fn target_at(&self, position: usize, set_length: usize) -> f64 {
        let span = set_length.saturating_sub(1).max(1) as f64;
        (self.target(position as f64 / span) + self.wave(position)).clamp(0.0, 1.0)
    }
}

/// Transition lengths and timing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TransitionConfig {
    /// Overlap lengths a `BlendBassSwap` may use, in beats (real mixes cluster at multiples of 32).
    pub blend_lengths_beats: Vec<u32>,
    /// Shortest `QuickBlend` overlap, in beats.
    pub quick_blend_min_beats: u32,
    /// Longest `QuickBlend` overlap, in beats.
    pub quick_blend_max_beats: u32,
    /// Duration of the low-band swap at a phrase boundary, in beats.
    pub bass_swap_beats: f64,
    /// Shortest crossfade used by `CutOnOne`, in milliseconds.
    pub cut_crossfade_min_ms: f64,
    /// Longest crossfade used by `CutOnOne`, in milliseconds.
    pub cut_crossfade_max_ms: f64,
    /// Phrase length in bars: phrase starts are section starts and every this many bars inside
    /// a section.
    pub phrase_bars: u32,
    /// How many of each track's best mix-in and mix-out cues are tried per pair.
    pub cue_candidates: u32,
    /// How many of each track's best mix-map points are tried per pair, as exits and as
    /// entries (the predicted hole and jump then choose among them).
    pub mix_point_candidates: u32,
    /// B's fader level during the first half of a blend, while A still plays at full level
    /// (keeps the sum within the loudness of one track plus about 2 dB).
    pub blend_incoming_level: f32,
    /// Echo-out delay time, in beats of A (0.75 is the classic dotted-eighth feel).
    pub echo_delay_beats: f64,
    /// Echo-out feedback; repeats decay by this factor.
    pub echo_feedback: f32,
    /// Echo-out send level at the moment A's dry signal stops.
    pub echo_send: f32,
    /// Beats over which the echo send rises before A's dry signal stops.
    pub echo_build_beats: u32,
    /// How long A's echo tail is allowed to ring after its dry signal stops, in seconds.
    pub echo_tail_s: f64,
    /// Shortest filter fade, in beats of A.
    pub filter_fade_min_beats: u32,
    /// Longest filter fade, in beats of A.
    pub filter_fade_max_beats: u32,
    /// Cutoff a filter fade closes A's low-pass to, in Hz.
    pub filter_closed_hz: f32,
    /// A filter fade into B's beatless intro needs that intro (near its end, where A has
    /// filtered away) to be at most this much quieter than the quieter of A before and B
    /// after, in LU. Quieter intros would open a hole in the mix; another technique is used.
    pub filter_fade_max_dip_lu: f64,
    /// Cutoff a `QuickBlend` sweeps A's high-pass up to, in Hz.
    pub quick_blend_hpf_hz: f32,
    /// Length of a `PlainCrossfade`, in seconds.
    pub plain_crossfade_s: f64,
    /// Where a blend with a bass swap (32 beats or longer) or a tempo ride (32 beats) may hand
    /// the bass over (ADR 0033); shorter ones swap from the middle.
    pub bass_swap_points: Vec<crate::transition::SwapPoint>,
    /// Echo delays an echo-out may use, beats of A (ADR 0033).
    pub echo_delays_beats: Vec<f64>,
    /// How long an echo-out's echo may ring after A's dry signal stops, bars (ADR 0033).
    pub echo_tail_bars: Vec<u32>,
    /// An echo-out's feedback is set so its repeats have fallen this far by the end of the
    /// tail, dB: a longer tail or a shorter delay feeds back more.
    pub echo_tail_decay_db: f64,
    /// Which song a filter fade may sweep (ADR 0033).
    pub filter_sweeps: Vec<crate::transition::FilterSweep>,
    /// Resonances (Q) a filter fade's filters may use; 0.707 has no peak (ADR 0033).
    pub filter_resonances: Vec<f32>,
    /// Beats of silence a cut on the one may leave before B lands (ADR 0033).
    pub cut_gap_beats: Vec<u32>,
    /// Express (skip) variants: overlap of a synced blend, in beats.
    pub express_blend_beats: u32,
    /// Express echo-out: beats over which the send rises.
    pub express_echo_build_beats: u32,
    /// Express plain crossfade, in seconds.
    pub express_crossfade_s: f64,
}

impl Default for TransitionConfig {
    fn default() -> Self {
        Self {
            blend_lengths_beats: vec![16, 32, 64],
            quick_blend_min_beats: 8,
            quick_blend_max_beats: 16,
            bass_swap_beats: 1.0,
            cut_crossfade_min_ms: 5.0,
            cut_crossfade_max_ms: 10.0,
            phrase_bars: 8,
            cue_candidates: 3,
            mix_point_candidates: 8,
            blend_incoming_level: 0.71,
            echo_delay_beats: 0.75,
            echo_feedback: 0.5,
            echo_send: 0.5,
            echo_build_beats: 4,
            echo_tail_s: 4.0,
            filter_fade_min_beats: 8,
            filter_fade_max_beats: 32,
            filter_closed_hz: 300.0,
            filter_fade_max_dip_lu: 2.0,
            quick_blend_hpf_hz: 1_000.0,
            plain_crossfade_s: 6.0,
            bass_swap_points: crate::transition::SwapPoint::ALL.to_vec(),
            echo_delays_beats: vec![0.5, 0.75, 1.0],
            echo_tail_bars: vec![1, 2],
            echo_tail_decay_db: 30.0,
            filter_sweeps: crate::transition::FilterSweep::ALL.to_vec(),
            filter_resonances: vec![0.707, 1.4],
            cut_gap_beats: vec![0, 1],
            express_blend_beats: 8,
            express_echo_build_beats: 2,
            express_crossfade_s: 3.0,
        }
    }
}

/// Cost terms of one template.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateCost {
    /// Fixed cost of choosing the template (lower is preferred).
    pub base: f64,
    /// How much tonal content of the two tracks overlaps, 0..1: scales the key-clash cost
    /// (a cut barely overlaps, a long blend fully).
    pub tonal_overlap: f64,
    /// What the family adds to a set that a listener notices, 0..1, subtracted from its cost
    /// and scaled by the style (ADR 0033, ADR 0036: twice the style). A plain crossfade has
    /// none.
    #[serde(default)]
    pub wow: f64,
    /// The family is offered only from this style on (TX-10, ADR 0036): the regular end of the
    /// scale keeps to the moves a listener expects. 0: at every style.
    #[serde(default)]
    pub min_style: f64,
}

/// Base cost, tonal overlap and wow of each family. Lower base cost means preferred when
/// feasible: long synced blends first, the plain crossfade last. The wow values are small
/// against the differences in base cost: they lean a choice, they do not decide a pair alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct TemplateCosts {
    /// `BlendBassSwap`.
    pub blend_bass_swap: TemplateCost,
    /// `QuickBlend`.
    pub quick_blend: TemplateCost,
    /// `TempoRampBlend`.
    pub tempo_ramp_blend: TemplateCost,
    /// `EchoOut`.
    pub echo_out: TemplateCost,
    /// `FilterFade`.
    pub filter_fade: TemplateCost,
    /// `CutOnOne`.
    pub cut_on_one: TemplateCost,
    /// `PlainCrossfade`.
    pub plain_crossfade: TemplateCost,
    /// `VocalSafeBlend` (TX-06).
    pub vocal_safe_blend: TemplateCost,
    /// `PartSwap` (TX-06).
    pub part_swap: TemplateCost,
    /// `DrumsBridge` (TX-06): no pitched part of A plays with B's, so no tonal overlap.
    pub drums_bridge: TemplateCost,
    /// `AcapellaBridge` (TX-06): a vocal over the other song's music, all tonal.
    pub acapella_bridge: TemplateCost,
    /// `HalfDoubleTime` (TX-06).
    pub half_double_time: TemplateCost,
    /// `MashupPassage` (TX-07): a vocal over the other song's music, all tonal; the map's
    /// score, not the key labels, prices the fit, and its wow is earned only by partners
    /// (`planner.mashup.partner_score`).
    pub mashup_passage: TemplateCost,
    /// `TeaseRecall` (TX-08): a blend onto the hook, with the hook teased before it.
    pub tease_recall: TemplateCost,
    /// `LoopIn` (TX-08): a bar of B's beat looped under A, then a quick blend.
    pub loop_in: TemplateCost,
    /// `EchoHold` (TX-09): A's frozen bar, then B: almost no tonal overlap.
    pub echo_hold: TemplateCost,
    /// `ReverbWash` (TX-09): A's tail (above the bass) rings a second or two under B.
    pub reverb_wash: TemplateCost,
    /// `RollDrop` (TX-09): A's roll, then B: no tonal overlap.
    pub roll_drop: TemplateCost,
    /// `DropSwap` (TX-09): a cut from A's build onto B's drop.
    pub drop_swap: TemplateCost,
    /// `DoubleDrop` (TX-09): both drops for 8 or 16 bars, all tonal.
    pub double_drop: TemplateCost,
    /// `Reset` (TX-09): a brake or spin-back, then B.
    pub reset: TemplateCost,
}

impl Default for TemplateCosts {
    fn default() -> Self {
        let c = |base, tonal_overlap, wow| TemplateCost {
            base,
            tonal_overlap,
            wow,
            min_style: 0.0,
        };
        // Families a regular set (style below 0.25 or 0.5) leaves out (TX-10).
        let from = |min_style, cost: TemplateCost| TemplateCost { min_style, ..cost };
        Self {
            blend_bass_swap: c(0.0, 1.0, 0.1),
            quick_blend: c(0.15, 0.6, 0.05),
            tempo_ramp_blend: c(0.1, 1.0, 0.1),
            echo_out: c(0.3, 0.15, 0.05),
            filter_fade: c(0.25, 0.5, 0.1),
            cut_on_one: c(0.35, 0.05, 0.07),
            plain_crossfade: c(0.8, 0.7, 0.0),
            vocal_safe_blend: c(0.05, 1.0, 0.12),
            part_swap: c(0.1, 1.0, 0.2),
            drums_bridge: c(0.15, 0.0, 0.2),
            acapella_bridge: c(0.15, 1.0, 0.3),
            half_double_time: c(0.1, 1.0, 0.15),
            mashup_passage: c(0.15, 1.0, 0.5),
            tease_recall: c(0.1, 1.0, 0.35),
            loop_in: c(0.1, 0.6, 0.2),
            echo_hold: c(0.35, 0.05, 0.25),
            reverb_wash: c(0.35, 0.1, 0.2),
            roll_drop: from(0.25, c(0.35, 0.05, 0.3)),
            drop_swap: c(0.25, 0.05, 0.4),
            double_drop: from(0.25, c(0.15, 1.0, 0.45)),
            reset: from(0.5, c(0.45, 0.0, 0.2)),
        }
    }
}

impl TemplateCosts {
    /// The cost terms of `template`.
    pub fn get(&self, template: crate::transition::TemplateKind) -> TemplateCost {
        use crate::transition::TemplateKind as T;
        match template {
            T::BlendBassSwap => self.blend_bass_swap,
            T::QuickBlend => self.quick_blend,
            T::TempoRampBlend => self.tempo_ramp_blend,
            T::EchoOut => self.echo_out,
            T::FilterFade => self.filter_fade,
            T::CutOnOne => self.cut_on_one,
            T::PlainCrossfade => self.plain_crossfade,
            T::VocalSafeBlend => self.vocal_safe_blend,
            T::PartSwap => self.part_swap,
            T::DrumsBridge => self.drums_bridge,
            T::AcapellaBridge => self.acapella_bridge,
            T::HalfDoubleTime => self.half_double_time,
            T::MashupPassage => self.mashup_passage,
            T::TeaseRecall => self.tease_recall,
            T::LoopIn => self.loop_in,
            T::EchoHold => self.echo_hold,
            T::ReverbWash => self.reverb_wash,
            T::RollDrop => self.roll_drop,
            T::DropSwap => self.drop_swap,
            T::DoubleDrop => self.double_drop,
            T::Reset => self.reset,
        }
    }

    fn iter(&self) -> [(TemplateCost, &'static str); 21] {
        [
            (self.blend_bass_swap, "planner.templates.blend_bass_swap"),
            (self.quick_blend, "planner.templates.quick_blend"),
            (self.tempo_ramp_blend, "planner.templates.tempo_ramp_blend"),
            (self.echo_out, "planner.templates.echo_out"),
            (self.filter_fade, "planner.templates.filter_fade"),
            (self.cut_on_one, "planner.templates.cut_on_one"),
            (self.plain_crossfade, "planner.templates.plain_crossfade"),
            (self.vocal_safe_blend, "planner.templates.vocal_safe_blend"),
            (self.part_swap, "planner.templates.part_swap"),
            (self.drums_bridge, "planner.templates.drums_bridge"),
            (self.acapella_bridge, "planner.templates.acapella_bridge"),
            (self.half_double_time, "planner.templates.half_double_time"),
            (self.mashup_passage, "planner.templates.mashup_passage"),
            (self.tease_recall, "planner.templates.tease_recall"),
            (self.loop_in, "planner.templates.loop_in"),
            (self.echo_hold, "planner.templates.echo_hold"),
            (self.reverb_wash, "planner.templates.reverb_wash"),
            (self.roll_drop, "planner.templates.roll_drop"),
            (self.drop_swap, "planner.templates.drop_swap"),
            (self.double_drop, "planner.templates.double_drop"),
            (self.reset, "planner.templates.reset"),
        ]
    }
}

/// Weights of the pair cost A→B: tempo distance, key clash (scaled by key confidence and the
/// template's tonal overlap), fit to the energy arc, cue quality, and overlapping two tracks'
/// main bodies (the vocal-clash risk while vocals are not detected).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SelectionConfig {
    /// Weight of the relative tempo gap (after half/double matching).
    pub tempo_weight: f64,
    /// Weight of the key-clash cost.
    pub key_weight: f64,
    /// Weight of the energy-arc cost.
    pub energy_weight: f64,
    /// Weight of poor cue scores.
    pub cue_weight: f64,
    /// Cost of an overlap where both tracks play body sections (not intro or outro). The
    /// proxy for vocal clashes when vocal activity is unknown.
    pub body_overlap_penalty: f64,
    /// Cost of an overlap where both tracks sing, when vocal activity is known (stems) but
    /// the stems are not loaded for playback.
    pub vocal_overlap_penalty: f64,
    /// Vocal activity (0..1) from which a section counts as singing.
    pub vocal_activity_threshold: f32,
    /// Cost per LU by which the outgoing song, before the transition starts changing it, or
    /// the incoming song, once the outgoing one is gone, sits further below its body level
    /// than `level_tolerance_lu` (8 s each; the scorecard's S3 and S4). Leaving from a quiet
    /// stretch or landing on one is what opens a hole in the mix.
    pub level_weight: f64,
    /// How far below body level a song may sit around a transition at no cost, LU (inside the
    /// scorecard's 4 LU gate).
    pub level_tolerance_lu: f64,
    /// Exits are looked for from this share of the outgoing song's audible span on (a DJ
    /// plays most of a song), unless the song has a hook (TX-05: then a minimum play time and
    /// the hooks heard decide, `planner.points`).
    pub exit_from_fraction: f64,
    /// Entries are looked for up to this share of the incoming song's audible span; a cut may
    /// enter later on the hook or a drop (TX-05, `planner.points`).
    pub entry_until_fraction: f64,
    /// Cost per LU by which the predicted hole (the scorecard's S1) exceeds
    /// `hole_tolerance_lu`.
    pub hole_weight: f64,
    /// Predicted hole allowed at no cost, LU (inside the scorecard's 3 LU gate).
    pub hole_tolerance_lu: f64,
    /// Cost per dB by which the predicted jump (S2) exceeds `jump_tolerance_db`, or
    /// `drop_jump_tolerance_db` for a technique that lands on the one.
    pub jump_weight: f64,
    /// Predicted jump allowed at no cost, dB (inside the scorecard's 4 dB gate).
    pub jump_tolerance_db: f64,
    /// Predicted jump allowed at no cost for a cut on the one, dB (inside its 8 dB gate).
    pub drop_jump_tolerance_db: f64,
    /// Cost per beat by which the predicted bass clash (the scorecard's S5: both basses within
    /// 6 dB of their body level) exceeds `bass_clash_tolerance_beats` (TX-01).
    pub bass_clash_weight: f64,
    /// Predicted bass clash allowed at no cost, beats.
    pub bass_clash_tolerance_beats: f64,
    /// A predicted bass clash longer than this fails the scorecard's gate (S5, one beat): the
    /// option pays `predicted_gate_cost` on top, so anything that passes wins.
    pub bass_clash_max_beats: f64,
    /// Longest time both songs may sound within 15 dB of their bodies when their analysed
    /// keys clash, seconds: the scorecard's key-clash gate. Longer pays
    /// `predicted_gate_cost` (TX-01).
    pub key_clash_max_s: f64,
    /// Longest time both songs may sing at once, each within 15 dB of its body, bars: the
    /// scorecard's vocal-clash gate (S6), predicted from the songs' vocal lines where they are
    /// known (TX-05). Longer pays `predicted_gate_cost`, and so does a predicted vocal cut
    /// (S11: the outgoing song leaves while a line is singing, unless it echoes out).
    pub vocal_clash_max_bars: f64,
    /// What an option pays for a predicted gate failure, on top of its other costs: more than
    /// any other part of a transition's cost, so it is chosen only when nothing else is left.
    pub predicted_gate_cost: f64,
    /// Cost per LU by which neighbouring songs' body levels, after loudness normalization,
    /// differ beyond `level_step_tolerance_lu` (the set scorecard's V6 gates 3 LU; a quiet
    /// master that normalization cannot raise far enough sits under its neighbours) (TX-01).
    pub level_step_weight: f64,
    /// Body-level difference between neighbours allowed at no cost, LU.
    pub level_step_tolerance_lu: f64,
    /// A technique that declares a moment must land on a first bar at most this far below the
    /// incoming song's body level, LU (the scorecard's S16); else it pays
    /// `predicted_gate_cost` (TX-02).
    pub impact_first_bar_lu: f64,
    /// ... and with its bass back within this of its body bass inside the first beat, dB (S16).
    pub impact_bass_db: f64,
    /// The scorecard's hole gate (S1), LU: a predicted hole within `gate_margin` of it pays
    /// `predicted_gate_cost` (TX-03: variety makes riskier options worth a look, so a near miss
    /// counts as a miss).
    pub hole_gate_lu: f64,
    /// The scorecard's jump gate (S2), dB, likewise.
    pub jump_gate_db: f64,
    /// The scorecard's jump gate for a technique that declares a moment, dB, likewise.
    pub drop_jump_gate_db: f64,
    /// How near its gate a predicted hole or jump counts as failing it, LU or dB (about the
    /// prediction's typical error).
    pub gate_margin: f64,
    /// How near its S16 limit a moment's predicted first bar counts as failing it, LU (TX-03:
    /// on real music cuts predicted inside the limit landed 0.2 to 0.4 LU outside it).
    pub impact_margin: f64,
    /// The share of a song an exit point aims to have played, from where its entry ended,
    /// over its audible span, at style 0.5 (TX-10, the set scorecard's V5;
    /// `planner.style.play_share`: a regular set plays a song longer, a funky one leaves
    /// sooner). An exit point's position score is how near it comes (within
    /// `play_share_tolerance`, half its score at the tolerance).
    pub play_share: f64,
    /// See `play_share`: the distance from it, as a share, at which a point's position score
    /// is half.
    pub play_share_tolerance: f64,
}

impl Default for SelectionConfig {
    fn default() -> Self {
        Self {
            tempo_weight: 0.3,
            key_weight: 0.6,
            energy_weight: 0.4,
            cue_weight: 0.2,
            body_overlap_penalty: 0.4,
            vocal_overlap_penalty: 1.0,
            vocal_activity_threshold: 0.5,
            level_weight: 0.15,
            level_tolerance_lu: 3.0,
            exit_from_fraction: 0.5,
            entry_until_fraction: 0.4,
            hole_weight: 0.2,
            hole_tolerance_lu: 2.5,
            jump_weight: 0.15,
            jump_tolerance_db: 3.5,
            drop_jump_tolerance_db: 7.0,
            bass_clash_weight: 0.2,
            bass_clash_tolerance_beats: 0.25,
            bass_clash_max_beats: 1.0,
            key_clash_max_s: 2.0,
            vocal_clash_max_bars: 0.5,
            predicted_gate_cost: 3.0,
            level_step_weight: 0.15,
            level_step_tolerance_lu: 2.0,
            impact_first_bar_lu: 2.0,
            impact_bass_db: 6.0,
            hole_gate_lu: 3.0,
            jump_gate_db: 4.0,
            drop_jump_gate_db: 8.0,
            gate_margin: 0.3,
            impact_margin: 0.7,
            play_share: 0.6,
            play_share_tolerance: 0.15,
        }
    }
}

/// When analysis is trusted enough for beat-synced transitions. Below either threshold a track
/// is still playable but only with unsynced templates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ConfidenceConfig {
    /// Minimum `grid_stability` for beat-synced templates.
    pub min_grid_stability_for_sync: f32,
    /// Minimum `meter_confidence` for beat-synced templates. Analysis calibrates meter
    /// confidence so 0.5 means a decisive downbeat vote (ADR 0007).
    pub min_meter_confidence_for_sync: f32,
}

impl Default for ConfidenceConfig {
    fn default() -> Self {
        Self {
            min_grid_stability_for_sync: 0.7,
            min_meter_confidence_for_sync: 0.5,
        }
    }
}

/// Look-ahead sequencing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SequencingConfig {
    /// Beam width of the look-ahead search.
    pub beam_width: u32,
    /// How many tracks ahead the search plans.
    pub lookahead_tracks: u32,
    /// Minimum number of other tracks between two tracks by the same artist.
    pub artist_separation_tracks: u32,
    /// Candidates per step, chosen by a cheap pre-score (tempo, key, energy) before full
    /// transition planning. Bounds planning time on large libraries.
    pub candidate_pool: u32,
    /// The planner never chooses a track whose audible span is shorter than this share of the
    /// library's median (interludes and skits, far shorter than the songs around them), nor
    /// than `min_track_max_s`, whichever is less; an operator may still request one.
    pub min_track_fraction: f64,
    /// See `min_track_fraction`: a track at least this long is never left out, in seconds.
    pub min_track_max_s: f64,
    /// How many of the songs compared for the next slot are kept, best first, to show why the
    /// DJ chose (the decision trace, HU-04). Changes nothing that is played.
    pub shortlist: u32,
}

impl Default for SequencingConfig {
    fn default() -> Self {
        Self {
            beam_width: 8,
            lookahead_tracks: 3,
            artist_separation_tracks: 3,
            candidate_pool: 24,
            min_track_fraction: 0.35,
            min_track_max_s: 60.0,
            shortlist: 6,
        }
    }
}

/// Operator requests.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct RequestConfig {
    /// When `play_next` arrives during a transition, the incoming track plays at least this many
    /// beats before the requested track mixes in.
    pub play_next_min_dwell_beats: u32,
    /// Default `within_tracks` for `play_soon`.
    pub play_soon_default_within: u32,
    /// A bridged route is used only if its cost beats the direct transition by this fraction.
    pub play_soon_bridge_margin: f64,
    /// `skip` asks the DJ to leave the song at the next good moment: within this many seconds
    /// (TR-14). Exit, next song and technique are chosen together, sooner only mildly
    /// preferred.
    pub skip_max_wait_s: f64,
    /// A song that has just arrived plays at least this long before `skip` leaves it, in
    /// seconds; a second `skip` overrides it.
    pub skip_min_stay_s: f64,
    /// A second `skip` while one is pending means "sooner": the move starts within this many
    /// beats, with a short technique, never a hard cut.
    pub skip_max_wait_beats: u32,
    /// A running transition compressed by `skip` finishes in at least this many beats.
    pub skip_compress_min_beats: u32,
    /// A running transition compressed by `skip` finishes in at most this many beats.
    pub skip_compress_max_beats: u32,
    /// A song the host vetoes is left out of the DJ's own choices for this many songs; a
    /// request for it still plays it (HU-06).
    pub veto_songs: u32,
}

impl Default for RequestConfig {
    fn default() -> Self {
        Self {
            play_next_min_dwell_beats: 32,
            play_soon_default_within: 3,
            play_soon_bridge_margin: 0.15,
            skip_max_wait_s: 60.0,
            skip_min_stay_s: 20.0,
            skip_max_wait_beats: 8,
            skip_compress_min_beats: 4,
            skip_compress_max_beats: 8,
            veto_songs: 8,
        }
    }
}

/// Variety and pacing (TX-03, ADR 0033): a transition's cost gains a repetition term from what
/// the last few transitions used, minus its family's wow, plus a charge when the moment budget
/// is spent; near-equal options are then chosen by the set's seed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct VarietyConfig {
    /// The style: how funky the set is, 0 (regular) to 1 (TX-10, TR-13, ADR 0036). It scales
    /// each family's wow and moves what `planner.style` names (how long a song plays, the
    /// moment budget, the families offered, the waves, the tempo and pitch limits). The
    /// default; a live set changes it with `POST /v1/style` and saves it with the session.
    pub style: f64,
    /// How many of the last transitions the repetition term remembers.
    pub window: u32,
    /// What using the family of the last transition again costs; earlier ones cost this times
    /// `recency_decay` per step back. Listeners notice a repeated technique. A big moment
    /// (TX-09) is remembered longer: the same one again within `moment_window` costs this in
    /// full.
    pub family_penalty: f64,
    /// Each step back multiplies the family penalty by this.
    pub recency_decay: f64,
    /// Extra cost of a family that both of the last two transitions used: a third in a row (the
    /// set scorecard's V2). Below `predicted_gate_cost`, so a run still beats a predicted
    /// gate failure.
    pub run_penalty: f64,
    /// The same variant (family, length, parameters) as the last transition costs this: it is
    /// refused whenever another option is within this margin (V2).
    pub variant_margin: f64,
    /// The moment budget's window, transitions.
    pub moment_window: u32,
    /// The most moments in any `moment_window` transitions, as a share, at style 0.5 (the set
    /// scorecard's V4 band for style 0.5 is 1 in 6 to 1 in 3). Before a window's worth of
    /// transitions has played, the share counts over those played (TX-09: no two moments
    /// open a set).
    pub moment_max_share: f64,
    /// What a moment costs when the budget is spent.
    pub moment_over_budget_cost: f64,
    /// Weight of a family's wow (`planner.templates.<family>.wow`) times twice the style: at
    /// style 0.5 the wow is subtracted as it stands.
    pub wow_weight: f64,
    /// Options within this of the cheapest are near-equal: the set's seed and the
    /// transition's index choose among them, so sets vary and still repeat exactly.
    pub choice_margin: f64,
    /// An option variety prefers over the cheapest must clear every predicted loudness gate
    /// (hole, jump, a moment's first bar) by this, LU or dB, and keep under half of every
    /// time gate (bass clash, key clash): variety never trades a predicted near miss for a
    /// change of technique (about twice the prediction's p90 error).
    pub safety_margin: f64,
    /// A reset (TX-09, `TemplateKind::Reset`) is refused while one was played in the last
    /// `reset_window − 1` transitions: at most one in this many.
    pub reset_window: u32,
    /// What a stem technique played with both songs' stems is worth over its stemless rivals,
    /// at style 0.5 (TX-10, the set scorecard's V7; `planner.style.stems_bonus` moves it).
    pub stems_bonus: f64,
    /// The spread term's window, transitions (TX-10, V1 and V3): the family shares of the last
    /// this many transitions.
    pub spread_window: u32,
    /// A family's share of the spread window (this transition counted) above which each more
    /// share costs `spread_penalty` (V1 gates the most used family at 40 %).
    pub spread_share: f64,
    /// Cost per unit of share over `spread_share`.
    pub spread_penalty: f64,
    /// What a family absent from the spread window is worth, at style 0.5 (V3's range;
    /// `planner.style.range_bonus` moves it).
    pub range_bonus: f64,
}

impl VarietyConfig {
    /// How many of the last transitions variety reads: the longest of its windows.
    pub fn history(&self) -> usize {
        self.window
            .max(self.moment_window)
            .max(self.spread_window)
            .max(self.reset_window.saturating_sub(1)) as usize
    }
}

impl Default for VarietyConfig {
    fn default() -> Self {
        Self {
            style: 0.5,
            window: 4,
            family_penalty: 0.4,
            recency_decay: 0.6,
            run_penalty: 1.0,
            variant_margin: 0.5,
            moment_window: 6,
            moment_max_share: 1.0 / 3.0,
            moment_over_budget_cost: 1.0,
            wow_weight: 1.0,
            choice_margin: 0.02,
            safety_margin: 1.0,
            reset_window: 10,
            stems_bonus: 0.15,
            spread_window: 20,
            spread_share: 0.34,
            spread_penalty: 4.0,
            range_bonus: 0.05,
        }
    }
}

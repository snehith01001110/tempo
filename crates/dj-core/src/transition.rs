//! Transition templates and the beat-domain transition description the planner produces.
//!
//! The planner chooses a template per pair of tracks and fills a [`TransitionSpec`] in beats and
//! bars. Compilation turns it into warp maps and automation lanes in output samples (a
//! [`crate::timeline::Timeline`]); the engine never sees a `TransitionSpec`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::TrackId;

/// The transition techniques the planner can choose from: each is a **family** (ADR 0033), a kind
/// of move whose parameters ([`TechniqueParams`]) are chosen per pair.
///
/// Each family is a pure function from two cue points, their analysis and its parameters to a
/// [`TransitionSpec`]. Each has preconditions (checked by the planner), declarations
/// ([`TemplateKind::declarations`]) and an "express" variant that `skip` uses to leave a track
/// quickly without a hard cut. The type keeps its M3 name, `TemplateKind`, so records written
/// before families had parameters still load.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TemplateKind {
    /// The long blend of beatmatched dance music. B enters on a phrase start with its lows
    /// removed; both play for 16, 32 or 64 beats; at a phrase boundary the low band swaps from A
    /// to B over about one beat so only one bassline ever plays; then A fades out.
    ///
    /// Needs: tempo gap within the free-sync limit (after half/double matching), trusted grids
    /// and meter on both tracks, and an overlap of A's outro with B's intro.
    BlendBassSwap,
    /// A short synced blend (8 to 16 beats) when there is no room for a long overlap. A is swept
    /// out with a rising high-pass while B lands on its phrase start.
    ///
    /// Needs: synced pair, trusted grids.
    QuickBlend,
    /// A synced blend for tempo gaps between the free-sync and ramp limits. Tempo moves
    /// gradually (no faster than the configured change per bar) before, during and after the
    /// overlap, so both tracks play at native speed outside it.
    ///
    /// Needs: tempo gap within the ramp limit, trusted grids.
    TempoRampBlend,
    /// Works for any pair. A's last phrase feeds a tempo-synced echo and its dry signal stops on
    /// a phrase boundary; the echo tail decays while B drops on its one. Key and tempo barely
    /// matter because only a decaying tail overlaps B.
    EchoOut,
    /// A filter sweep (low-pass closing or high-pass opening) carries one track out while the
    /// other comes in across a beatless passage, so mismatched beats never play together.
    ///
    /// Needs: a beatless intro on B or a beatless outro on A.
    FilterFade,
    /// A clean edit on a phrase boundary: A stops and B starts on its one, joined by a 5 to 10 ms
    /// crossfade so the cut cannot click. Works for any pair; the classic way to switch genre.
    /// With a gap ([`TechniqueParams::cut_gap_beats`]) A stops that many beats early, and the
    /// floor holds its breath for a beat before B lands: a moment.
    CutOnOne,
    /// An equal-power crossfade without beat alignment. The fallback when analysis is missing
    /// or untrusted, and the fail-safe when no other plan is valid near the end of a track.
    PlainCrossfade,
    /// A blend that keeps the two vocals apart (TX-06). B's drums come first; A's vocal ends
    /// with the line it is singing at the middle, and B's vocal comes in on the next bar line,
    /// never before the middle. Bar by bar: B's drums rise from the pivot while A plays on;
    /// B's music joins at the bass swap (or before its vocal); the low end changes hands as in
    /// a blend; A fades as in a blend. Without stems, B's mid band (where its vocal sits) opens
    /// over the bar before its vocal is due, and only the timing keeps the vocals apart: A must
    /// sing nothing from then on and B nothing before.
    ///
    /// Needs: what the blend needs, and both songs' vocal lines.
    VocalSafeBlend,
    /// Over 16 or 32 beats the songs trade parts (TX-06): drums over the first bar, the bass at
    /// the middle (on a bar), the music three quarters in, A's vocal there too or at the end
    /// of the line it is singing, B's vocal a beat later; each part plays from one song at a
    /// time and the level holds.
    ///
    /// Needs: both songs' stems, what the blend needs, A's line at the three-quarter mark over
    /// two beats before the end. Never chosen without stems.
    PartSwap,
    /// Only A's drums carry the beat under B (TX-06): A's bass, music and vocal leave over the
    /// beat before the middle of the overlap, where B's music and vocal arrive; at the end
    /// A's drums hand over to B's drums and bass. No pitched part of A sounds with one of B,
    /// so the keys need not agree.
    ///
    /// Needs: both songs' stems, a beat-matchable pair, A's vocal lines and no line of A
    /// across the middle. Never chosen without stems.
    DrumsBridge,
    /// One song's vocal sings over the other's instrumental (TX-06), on the two decks with
    /// stem lanes ([`AcapellaDirection`]). Outgoing: A's instrumental leaves over the two beats
    /// before the middle as B's arrives, A's vocal sings on to the end of its line, and B's
    /// vocal comes in at the end. Incoming: A is not singing; B's vocal arrives over A's
    /// instrumental from the pivot, and B's instrumental takes over at the middle. Never two
    /// vocals at once, and one song's drums carry the beat.
    ///
    /// Needs: both songs' stems and vocal lines, keys that fit; outgoing, A singing across the
    /// middle and its line over by the beat before the end; incoming, A silent from a bar
    /// before the pivot and B singing in the first half. Never chosen without stems.
    AcapellaBridge,
    /// A blend between songs whose tempos fold at 2:1 (70 with 140, 85 with 170; TX-06): one
    /// groove at a time. B's drums (without stems, its highs) stay out until the bass swap,
    /// where A's leave as B's arrive; a half-time and a double-time pattern never play
    /// together.
    ///
    /// Needs: a pair matched at double or half time, and what the blend needs.
    HalfDoubleTime,
    /// A mashup passage (TX-07, ADR 0035): for 16 to 32 bars one song's vocal sings over the
    /// other song's instrumental, on bars the mashup map found to fit, note against note
    /// (`crate::mashup`). Outgoing ([`AcapellaDirection::Outgoing`]): over the first bar of the
    /// passage B's drums and music rise without its vocal and A's instrumental leaves, the
    /// low end changing hands on the bar line; A's vocal sings on over B to the end of the
    /// line it is singing at the passage's end, into an echo, and B's own vocal comes in on
    /// the next bar line. Incoming: A's vocal stops at the pivot (A is between lines) and B's
    /// vocal alone sings over A's instrumental for the passage; at its end B's drums, bass and
    /// music take over from A's on a bar line. Never two vocals at once, never two basslines,
    /// one song's drums at a time; the instrumental is the song that may be pitched (the map's
    /// shift), the vocal keeps its key.
    ///
    /// Needs: both songs' stems and vocal lines, an entry of the mashup map for the pair in
    /// this direction, and what the blend needs. Never chosen without stems.
    MashupPassage,
    /// Tease and recall (TX-08): a few bars of the incoming song's hook play under the
    /// outgoing song, go away, and the song arrives for real a while later on that hook. Bar
    /// by bar: on a downbeat of A, 16 or 32 bars ([`TeaseParams::gap_bars`]) before the real
    /// transition, B's strongest hook bars (AN-04) come in on a deck of their own, beat-matched
    /// to A, without their low end (A keeps the bass) and, when A sings and B's stems are
    /// there, without B's vocal; 4 or 8 bars later they leave over a beat. A plays on alone.
    /// Then a blend with a bass swap enters B on that hook, or a phrase before it so the blend
    /// leads into it: the listener hears the hook promised, then delivered.
    ///
    /// Needs: B's hook, a beat-matchable pair without a tempo ramp at the tease, a fourth deck,
    /// and either B's stems, A silent over the tease, or teased bars without a voice. Counts
    /// against the moment budget as half a moment.
    TeaseRecall,
    /// Loop-in (TX-08): for a song that starts at full band (no intro to blend over) but with
    /// drums at its entry, one bar of its beat loops under the outgoing song to make the intro
    /// it never had. Bar by bar: B's entry bar comes in under A on A's phrase start, rising
    /// over the bar, without its low end (and with B's stems, its drums alone), and loops 4 or
    /// 8 times ([`LoopInParams::passes`]); on the release B runs on into its second bar with
    /// its low end and the rest of its parts, while A's low end leaves and A fades over the
    /// release (a quick blend). Every wrap is a jump in B's warp map (ADR 0025), crossfaded so
    /// the seam does not click (S17).
    ///
    /// Needs: a beat-matchable pair at 1 : 1, B's mix map saying it opens at full band or
    /// with a voice, drums at the entry bar, and no voice in it unless B's stems mute it.
    /// Counts against the moment budget as half a moment.
    LoopIn,
    /// Echo hold into a drop (TX-09): A's last bar is frozen in the echo and spins while the
    /// floor waits, then B drops on its one. Bar by bar: a beat before the frozen bar A's low
    /// end leaves; over that bar A plays on and fills the echo (a delay of one bar, no
    /// feedback); then A's dry signal stops and the echo is held ([`MomentParams::beats`]: one
    /// or two bars), repeating the bar at its level without its bass; on the pivot the echo
    /// is cut and B lands on its downbeat with its own bass. A riser may swell under the hold
    /// ([`MomentParams::riser`]). Works across any tempo or key gap: only A's frozen bar and
    /// then B sound.
    ///
    /// Needs: A's bar under the echo's longest delay, trusted downbeats on both, and a strong
    /// entry on B (a hook, a drop, or a downbeat with drums at body level). A moment.
    EchoHold,
    /// Reverb wash (TX-09): A dissolves into the reverb and B enters on the one. Bar by bar:
    /// over the last 2 or 4 beats before the pivot ([`MomentParams::beats`]) A's send to the
    /// reverb rises to full while its fader eases down so dry and wet together hold the
    /// level; on the pivot A's fader closes, its reverb tail (the engine's decay, about 2 s,
    /// high-passed so it carries no bass) rings on under B, which lands on its downbeat.
    ///
    /// Needs: trusted downbeats on B and a strong entry. Works across any gap. A moment.
    ReverbWash,
    /// Roll into a drop (TX-09): A's last bar loops shorter and shorter (4, 2, 1 and half a
    /// beat) under a rising high-pass, optionally a beat of silence, then B lands. Bar by bar:
    /// over the last 4 or 8 beats before the pivot ([`MomentParams::beats`]) A's playback
    /// jumps back to the roll's first downbeat after each loop (EN-01 jumps, crossfaded so a
    /// seam cannot click), the loops halving: with 8 beats, 4, 2, 1, ½ and ½; with 4, 2, 1, ½
    /// and ½. A's high-pass climbs over the roll so the bass is gone before B's arrives. With
    /// a gap ([`MomentParams::gap_beats`]) the last beat is silent. A riser may climb with it.
    ///
    /// Needs: trusted downbeats on both and a strong entry. Works across any gap. A moment.
    RollDrop,
    /// Drop swap (TX-09): A's build plays; where A's own drop would land, B's drop lands
    /// instead. A clean cut on A's drop downbeat onto B's drop downbeat, joined by a short
    /// crossfade so it cannot click; a riser may climb over A's build.
    ///
    /// Needs: a build in A ending on a drop (AN-02), a drop in B with enough of B after it,
    /// trusted downbeats on both, and a tempo gap within `planner.moments.drop_swap_max_gap`
    /// so the drop lands near the build's tempo. A moment.
    DropSwap,
    /// Double drop (TX-09): both songs' drops play together for 8 or 16 bars with one bass,
    /// then A leaves. Bar by bar: B enters on its drop's downbeat, beat-matched, exactly where
    /// A's drop lands; from that downbeat A's low end is out (B's bass is the only bass) and
    /// both faders sit at `planner.moments.double_drop_level` so the two drops add up to about
    /// one; over the bar before the end A fades out and B rises to full.
    ///
    /// Needs: a drop in each, a tempo gap within `planner.moments.double_drop_max_gap` (no
    /// ramp), keys that fit (the same, adjacent or relative), and both downbeats trusted. A
    /// moment.
    DoubleDrop,
    /// Reset (TX-09): a brake or a spin-back clears the floor, then B starts on its one. Bar
    /// by bar: over the 1 or 2 beats before the pivot ([`MomentParams::beats`]) A slows to a
    /// stop like a turntable whose motor is cut (its pitch falling with it) or, with
    /// [`MomentParams::spin_back`], is pulled backwards and fades; on the pivot B lands on its
    /// downbeat.
    ///
    /// Needs: a tempo gap over `planner.moments.reset_min_tempo_gap` (or B much calmer than A,
    /// the bottom of a wave), a strong entry, trusted downbeats on B; at most one in
    /// `planner.moments.reset_window` transitions. A moment.
    Reset,
}

impl TemplateKind {
    /// Every family, in a fixed order.
    pub const ALL: [TemplateKind; 21] = [
        TemplateKind::BlendBassSwap,
        TemplateKind::QuickBlend,
        TemplateKind::TempoRampBlend,
        TemplateKind::EchoOut,
        TemplateKind::FilterFade,
        TemplateKind::CutOnOne,
        TemplateKind::PlainCrossfade,
        TemplateKind::VocalSafeBlend,
        TemplateKind::PartSwap,
        TemplateKind::DrumsBridge,
        TemplateKind::AcapellaBridge,
        TemplateKind::HalfDoubleTime,
        TemplateKind::MashupPassage,
        TemplateKind::TeaseRecall,
        TemplateKind::LoopIn,
        TemplateKind::EchoHold,
        TemplateKind::ReverbWash,
        TemplateKind::RollDrop,
        TemplateKind::DropSwap,
        TemplateKind::DoubleDrop,
        TemplateKind::Reset,
    ];

    /// The big moments of TX-09: each declares a moment at its pivot, where B lands.
    pub const MOMENTS: [TemplateKind; 6] = [
        TemplateKind::EchoHold,
        TemplateKind::ReverbWash,
        TemplateKind::RollDrop,
        TemplateKind::DropSwap,
        TemplateKind::DoubleDrop,
        TemplateKind::Reset,
    ];

    /// The family's name on the wire and in reports (`blend_bass_swap`, `echo_out`, ...).
    pub const fn name(self) -> &'static str {
        match self {
            TemplateKind::BlendBassSwap => "blend_bass_swap",
            TemplateKind::QuickBlend => "quick_blend",
            TemplateKind::TempoRampBlend => "tempo_ramp_blend",
            TemplateKind::EchoOut => "echo_out",
            TemplateKind::FilterFade => "filter_fade",
            TemplateKind::CutOnOne => "cut_on_one",
            TemplateKind::PlainCrossfade => "plain_crossfade",
            TemplateKind::VocalSafeBlend => "vocal_safe_blend",
            TemplateKind::PartSwap => "part_swap",
            TemplateKind::DrumsBridge => "drums_bridge",
            TemplateKind::AcapellaBridge => "acapella_bridge",
            TemplateKind::HalfDoubleTime => "half_double_time",
            TemplateKind::MashupPassage => "mashup_passage",
            TemplateKind::TeaseRecall => "tease_recall",
            TemplateKind::LoopIn => "loop_in",
            TemplateKind::EchoHold => "echo_hold",
            TemplateKind::ReverbWash => "reverb_wash",
            TemplateKind::RollDrop => "roll_drop",
            TemplateKind::DropSwap => "drop_swap",
            TemplateKind::DoubleDrop => "double_drop",
            TemplateKind::Reset => "reset",
        }
    }

    /// Whether the family plays only with both songs' stems (TX-06): it has no stemless form
    /// and is never chosen without them.
    pub const fn needs_stems(self) -> bool {
        matches!(
            self,
            TemplateKind::PartSwap
                | TemplateKind::DrumsBridge
                | TemplateKind::AcapellaBridge
                | TemplateKind::MashupPassage
        )
    }

    /// What the family declares to the scorecard (ADR 0022, 0033): a cut and the big moments
    /// of TX-09 contain a moment (B lands on its one at the pivot, so S2 allows a drop's jump
    /// and S16 judges the landing); no family contains a build (none arrives quiet on
    /// purpose).
    pub const fn declarations(self) -> Declarations {
        Declarations {
            build: false,
            moment: matches!(
                self,
                TemplateKind::CutOnOne
                    | TemplateKind::EchoHold
                    | TemplateKind::ReverbWash
                    | TemplateKind::RollDrop
                    | TemplateKind::DropSwap
                    | TemplateKind::DoubleDrop
                    | TemplateKind::Reset
            ),
        }
    }

    /// How much the family counts against the moment budget (ADR 0033, TX-08): a declared
    /// moment 1, a tease and recall or a loop-in half (each is felt, neither lands a drop),
    /// anything else 0.
    pub const fn moment_weight(self) -> f64 {
        if self.declarations().moment {
            1.0
        } else if matches!(self, TemplateKind::TeaseRecall | TemplateKind::LoopIn) {
            0.5
        } else {
            0.0
        }
    }

    /// Whether the family is short enough to leave or enter on a half phrase (AN-01, TX-05):
    /// four bars into an eight-bar phrase. A quick blend, an echo-out and a cut are over within
    /// a bar or four, so they may land on the music's own four-bar lines; a long blend or a
    /// fade keeps to phrase starts, and so does the scorecard's S10 for it (ADR 0050).
    pub const fn is_short(self) -> bool {
        matches!(
            self,
            TemplateKind::QuickBlend | TemplateKind::EchoOut | TemplateKind::CutOnOne
        )
    }

    /// Whether the template aligns beat grids (and therefore needs trusted grids and meter).
    pub const fn is_synced(self) -> bool {
        matches!(
            self,
            TemplateKind::BlendBassSwap
                | TemplateKind::QuickBlend
                | TemplateKind::TempoRampBlend
                | TemplateKind::VocalSafeBlend
                | TemplateKind::PartSwap
                | TemplateKind::DrumsBridge
                | TemplateKind::AcapellaBridge
                | TemplateKind::HalfDoubleTime
                | TemplateKind::MashupPassage
                | TemplateKind::TeaseRecall
                | TemplateKind::LoopIn
                | TemplateKind::DoubleDrop
        )
    }
}

/// How tempo is handled during a transition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TempoPlan {
    /// Both tracks play at native speed; beats are not aligned.
    Native,
    /// Beats are aligned. B's beat `incoming_bar`'s downbeat + `beats_ratio × m` plays together
    /// with A's beat at the pivot + `m`. Tempo moves from A's tempo to B's tempo over a ramp
    /// that covers the overlap and extends `ramp_before_beats` before it (A alone) and
    /// `ramp_after_beats` after it (B alone), so each track plays at native speed outside the
    /// ramp.
    Synced {
        /// B beats per A beat: 1, or 2 / ½ for double- and half-time matches.
        beats_ratio: f64,
        /// Master beats of ramp before the overlap.
        ramp_before_beats: u32,
        /// Master beats of ramp after the overlap.
        ramp_after_beats: u32,
    },
}

/// A planned transition, in the musical domain.
///
/// Every transition has a pivot: a moment of A (`outgoing_s`) and a moment of B
/// (`incoming_s`) that play at the same output instant. What happens around it depends on the
/// template:
///
/// - synced blends and filter fades: the overlap starts at the pivot and lasts
///   `length_beats` of A;
/// - echo-out: A's echo builds over `length_beats` before the pivot, A's dry signal stops at the
///   pivot and B lands on its one there;
/// - cut: A stops and B starts at the pivot;
/// - plain crossfade: the crossfade starts at the pivot and lasts `length_s`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TransitionSpec {
    /// Technique.
    pub template: TemplateKind,
    /// The shortened variant used by `skip`.
    pub express: bool,
    /// Track being mixed out (A).
    pub outgoing: TrackId,
    /// Track being mixed in (B).
    pub incoming: TrackId,
    /// A's bar at the pivot (`None` when A has no usable grid).
    pub outgoing_bar: Option<i32>,
    /// A's time at the pivot, in seconds of A's audio.
    pub outgoing_s: f64,
    /// B's bar at the pivot (`None` when B has no usable grid).
    pub incoming_bar: Option<i32>,
    /// B's time at the pivot, in seconds of B's audio.
    pub incoming_s: f64,
    /// Length in A's beats (see the type's documentation for what it measures per template).
    pub length_beats: u32,
    /// Length in seconds at A's native speed.
    pub length_s: f64,
    /// Tempo handling.
    pub tempo: TempoPlan,
    /// Pitch shift applied to B for as long as it plays, in semitones (normally −1, 0 or +1).
    pub pitch_shift_semitones: i8,
    /// The family's parameters chosen for this pair (ADR 0033). Absent in records written
    /// before TX-02: every parameter then takes the value the family had fixed before.
    #[serde(default)]
    pub params: TechniqueParams,
    /// What links the incoming song to the set, when a link helped choose it (TX-11, ADR
    /// 0036): a word both titles share, the same artist twice, a run from one era, a key lift
    /// or a contrast. Absent when no link was used, and in records before TX-11. It says how
    /// the song was chosen, not how it is mixed: compilation never reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<SongLink>,
}

/// A link that helped choose the incoming song (TX-11, ADR 0036): a small bonus among
/// candidates that are already clean. The show says it in one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongLink {
    /// Which link.
    pub kind: LinkKind,
    /// What links the songs, at most five entries, as a caption quotes them:
    /// - `title_word`: the words both titles share, lower case ("night");
    /// - `double`: the artist's name as the incoming song's tag gives it, cut to five words;
    /// - `era`: the decade ("1980s");
    /// - `lift`: the step up in semitones ("+1" or "+2"), then the outgoing and the incoming
    ///   key codes as played ("1m", "3m");
    /// - `contrast`: what changes most, in words ("slower", "fewer drums"), at most two.
    pub words: Vec<String>,
}

/// The kinds of link between two songs (TX-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// Both titles share a word ("Night Moves" into "Night Drive").
    TitleWord,
    /// The same artist twice in a row, on purpose (artist separation otherwise keeps them
    /// apart).
    Double,
    /// A third song in a row from one decade, a decade that is not most of the library.
    Era,
    /// The incoming song is one or two semitones above the outgoing one, as played: a lift.
    Lift,
    /// After three songs that sound alike, one that sounds clearly different (the sound
    /// character, AN-06).
    Contrast,
}

impl LinkKind {
    /// Every kind, in a fixed order.
    pub const ALL: [LinkKind; 5] = [
        LinkKind::TitleWord,
        LinkKind::Double,
        LinkKind::Era,
        LinkKind::Lift,
        LinkKind::Contrast,
    ];

    /// Its name on the wire (`title_word`, `double`, `era`, `lift`, `contrast`).
    pub const fn name(self) -> &'static str {
        match self {
            LinkKind::TitleWord => "title_word",
            LinkKind::Double => "double",
            LinkKind::Era => "era",
            LinkKind::Lift => "lift",
            LinkKind::Contrast => "contrast",
        }
    }
}

impl TransitionSpec {
    /// What this transition declares to the scorecard.
    pub fn declarations(&self) -> Declarations {
        self.template.declarations()
    }

    /// The variant: family, length and parameters (the set scorecard's V2 and the planner's
    /// variety, ADR 0033). Two transitions with the same variant sound alike.
    pub fn variant(&self) -> String {
        let mut v = format!("{}/{}", self.template.name(), self.length_beats);
        let p = &self.params;
        if let Some(s) = p.bass_swap {
            v.push_str(&format!("/swap-{}", s.name()));
        }
        if let Some(e) = p.echo {
            v.push_str(&format!("/echo-{}b-{}bar", e.delay_beats, e.tail_bars));
            if e.vocal_only {
                v.push_str("/vocal");
            }
        }
        if let Some(d) = p.acapella {
            v.push_str(&format!("/{}", d.name()));
        }
        if let Some(m) = p.mashup {
            v.push_str(&format!("/{}bars", m.bars));
        }
        if let Some(t) = p.tease {
            v.push_str(&format!("/tease-{}-{}", t.bars, t.gap_bars));
            if !t.vocal {
                v.push_str("/no-vocal");
            }
        }
        if let Some(l) = p.loop_in {
            v.push_str(&format!("/loop-{}", l.passes));
        }
        if let Some(m) = p.moment {
            v.push_str(&format!("/moment-{}", m.beats));
            if m.gap_beats > 0 {
                v.push_str(&format!("/silence-{}", m.gap_beats));
            }
            if m.spin_back {
                v.push_str("/spin");
            }
            if m.riser {
                v.push_str("/riser");
            }
        }
        if let Some(f) = p.filter {
            v.push_str(&format!("/{}-q{}", f.swept.name(), f.resonance));
        }
        if p.cut_gap_beats > 0 {
            v.push_str(&format!("/gap-{}", p.cut_gap_beats));
        }
        if self.express {
            v.push_str("/express");
        }
        v
    }
}

/// What a transition contains that the scorecard must know (ADR 0022, 0033).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Declarations {
    /// It arrives quiet and builds on purpose: exempt from S4 (entry below body).
    pub build: bool,
    /// It contains a moment (a drop, a cut, a reset) that lands at the pivot on the incoming
    /// song's downbeat: S2 allows a drop's jump and S16 judges the landing.
    pub moment: bool,
}

/// What a clip is to the transition that holds it (ADR 0025, EN-02). A transition has its
/// outgoing and incoming clips, and may add clips of either song: a tease of the incoming song
/// before its real entry, one song's stems on a deck of their own, a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipRole {
    /// The song that leaves (the clip it plays on until it is out).
    Outgoing,
    /// The song that arrives (its real entry).
    Incoming,
    /// Bars of the incoming song played under the outgoing one, ending before its real entry.
    Tease,
    /// One song's vocal (or another part) on a deck of its own while the rest plays elsewhere.
    Acapella,
    /// A loop of either song on a deck of its own.
    Loop,
}

impl ClipRole {
    /// The roles of a transition recorded before roles were (its two clips, in order).
    pub const TWO_CLIPS: [ClipRole; 2] = [ClipRole::Outgoing, ClipRole::Incoming];
}

/// Where a blend hands the low end from A to B (ADR 0033): the first bar from this share of
/// the overlap where B's own material carries the mix, else the overlap's last beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SwapPoint {
    /// From a quarter of the overlap: B's bass takes over early and carries most of the blend.
    Early,
    /// From the middle (the M8 rule).
    Middle,
    /// From three quarters: A's bass holds until late, B arrives as a lighter layer first.
    Late,
}

impl SwapPoint {
    /// Every swap point.
    pub const ALL: [SwapPoint; 3] = [SwapPoint::Early, SwapPoint::Middle, SwapPoint::Late];

    /// Its share of the overlap.
    pub const fn fraction(self) -> f64 {
        match self {
            SwapPoint::Early => 0.25,
            SwapPoint::Middle => 0.5,
            SwapPoint::Late => 0.75,
        }
    }

    /// Its name in variants.
    pub const fn name(self) -> &'static str {
        match self {
            SwapPoint::Early => "early",
            SwapPoint::Middle => "middle",
            SwapPoint::Late => "late",
        }
    }
}

/// Which song a filter fade sweeps (ADR 0033).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FilterSweep {
    /// A's low-pass closes over the whole fade while B rises unfiltered: A recedes into a
    /// muffled distance.
    Outgoing,
    /// B's high-pass opens over the whole fade while A fades unfiltered: B arrives thin and
    /// fills out.
    Incoming,
    /// B's high-pass opens over the whole fade and A's low-pass closes over its second half:
    /// the two trade the spectrum.
    Both,
}

impl FilterSweep {
    /// Every sweep.
    pub const ALL: [FilterSweep; 3] = [
        FilterSweep::Outgoing,
        FilterSweep::Incoming,
        FilterSweep::Both,
    ];

    /// Its name in variants.
    pub const fn name(self) -> &'static str {
        match self {
            FilterSweep::Outgoing => "sweep-out",
            FilterSweep::Incoming => "sweep-in",
            FilterSweep::Both => "sweep-both",
        }
    }
}

/// An echo-out's echo (ADR 0033).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EchoParams {
    /// Delay, beats of A (½ is straight eighths, ¾ the dotted-eighth feel, 1 a quarter).
    pub delay_beats: f64,
    /// Feedback, chosen with the delay so the echo has faded by the end of the tail.
    pub feedback: f32,
    /// Bars the echo rings after A's dry signal stops; then its feedback closes.
    pub tail_bars: u32,
    /// Only A's vocal is echoed out (TX-06, with A's stems): A's drums, bass and music leave
    /// over the build, so its last line alone feeds the echo and rings in the tail. Absent in
    /// records before TX-06: the whole song.
    #[serde(default)]
    pub vocal_only: bool,
}

/// Which way an acapella bridge goes (TX-06).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AcapellaDirection {
    /// A's vocal sings on over B's instrumental.
    Outgoing,
    /// B's vocal arrives over A's instrumental.
    Incoming,
}

impl AcapellaDirection {
    /// Both directions.
    pub const ALL: [AcapellaDirection; 2] =
        [AcapellaDirection::Outgoing, AcapellaDirection::Incoming];

    /// Its name in variants.
    pub const fn name(self) -> &'static str {
        match self {
            AcapellaDirection::Outgoing => "acapella-out",
            AcapellaDirection::Incoming => "acapella-in",
        }
    }
}

/// A filter fade's filter (ADR 0033).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FilterParams {
    /// Which song is swept.
    pub swept: FilterSweep,
    /// Resonance of the swept filters, as Q (0.707 is no peak).
    pub resonance: f32,
}

/// A family's parameters (ADR 0033). Each is set only for the families it belongs to; an
/// absent one means the value the family had fixed before TX-02, so old records replay as
/// they played.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct TechniqueParams {
    /// Blends with a bass swap and tempo rides: where the bass changes hands.
    pub bass_swap: Option<SwapPoint>,
    /// Echo-out: the echo.
    pub echo: Option<EchoParams>,
    /// Filter fade: the filter.
    pub filter: Option<FilterParams>,
    /// Cut on the one: beats of silence before B lands (0 or 1).
    pub cut_gap_beats: u32,
    /// Acapella bridge and mashup passage: whose vocal bridges (TX-06, TX-07).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acapella: Option<AcapellaDirection>,
    /// Mashup passage: its length and how well the map found the parts to fit (TX-07).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mashup: Option<MashupParams>,
    /// Tease and recall: the tease (TX-08).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tease: Option<TeaseParams>,
    /// Loop-in: the loop (TX-08).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loop_in: Option<LoopInParams>,
    /// The big moments (TX-09): how long the move runs before B lands, and its options.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moment: Option<MomentParams>,
}

/// A big moment's parameters (TX-09).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct MomentParams {
    /// Beats of A the move takes before B lands: an echo hold's held beats (one or two
    /// bars), a reverb wash's rising send (2 or 4), a roll's (4 or 8), a reset's brake or
    /// spin (1 or 2); for a double drop, the beats both drops play; 0 for a drop swap.
    pub beats: u32,
    /// Roll: beats of silence before B lands (0 or 1).
    pub gap_beats: u32,
    /// A riser swells over the beats before B lands (only from `planner.moments.riser_min_style`).
    pub riser: bool,
    /// Reset: a spin-back (A pulled backwards) instead of a brake.
    pub spin_back: bool,
}

/// A tease's parameters (TX-08): which of the incoming song's bars it plays, how many, and
/// how long before the real transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TeaseParams {
    /// B's first teased bar: the start of its hook's strongest bars (AN-04).
    pub hook_bar: i32,
    /// Bars teased (4 or 8).
    pub bars: u32,
    /// Bars of A between the tease's end and the real transition's pivot (16 to 32).
    pub gap_bars: u32,
    /// The tease plays B's vocal. False when A sings over it and B's stems let the vocal out.
    pub vocal: bool,
}

/// A loop-in's parameters (TX-08).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LoopInParams {
    /// Times B's entry bar plays before the song runs on (4 or 8).
    pub passes: u32,
    /// Master beats from the release over which A leaves (a quick blend).
    pub release_beats: u32,
}

/// A mashup passage's parameters (TX-07, ADR 0035).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MashupParams {
    /// Bars of the vocal's song over the other's instrumental.
    pub bars: u32,
    /// The mashup map's score for the passage (mean note fit, 0 to 1).
    pub score: f32,
}

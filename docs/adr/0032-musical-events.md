# ADR 0032: Musical events in the analysis

Status: Accepted (2026-12-03). Amends ADR 0008 (structure) and ADR 0023 (the mix map).

## Context

Sections had a role of "high" or "low" against the median energy, plus intro and outro by
position, and the analysis knew no musical events: no breakdowns, builds, drops or hooks
(`docs/m10/plan.md` 2.1, item 6). TX-05, TX-08 and TX-09 need them: leave after the second hook,
tease a hook, land a transition on a drop. AN-02 asks for events from signal features, no
model, and section labels tested against the fixtures' truth; AN-04 asks for the hook from
repetition (AN-01), singing (AN-03) and loudness.

## Decision

**Events** (`TrackAnalysis::events`, `dj_analysis::events`), from what the beat analysis
measures bar by bar: whether drums play (the mix map's test), the low band below 150 Hz (its
median beat, kicks count), the low band's floor (the quietest fifth of a bar's 10 ms frames:
what sounds between the kicks, which is the bass), attack density and brightness (the mel
centroid). Thresholds are in `analysis.events`.

- *Breakdown:* inside the body (from the first to the last bar with drums over a sounding low
  band), at least 4 bars without drums or without the low band.
- *Build:* ends where a drop lands, after or inside a breakdown. Either drums back without the
  bass (at least 2 bars), or the breakdown's last bars (at least 4) getting steadily denser or
  brighter (a line explaining 80 % of the variance, rising by half) with the low band absent
  or falling.
- *Drop:* after a breakdown or a build, the beat where the bass comes back to within 2 dB of
  its body level over the next two bars, having risen at least 3 dB, with drums. It is placed
  on the **beat** where the bass returns, searched from the bar before the landing bar to its
  end, so a bar numbering that is off (a kick-only intro hides the downbeat; the DSP grid on
  `edm_drop_128` stretches one bar over the breakdown's start) does not move it. Its strength is
  the bass's rise.
- The overall level is not used for a drop: on the fixtures (and in sung pop) a breakdown with
  a sung line is as loud as the drop after it (`edm_drop_128`: the drop is 13 LU under the
  breakdown), so "the level reaches body level" cannot tell them apart. The bass can.
- Drops only follow breakdowns. Drums without the bass at the start of a song (a kick-only DJ
  intro) and then the bass entering is not a drop.

**Section labels** (`Section::label`: a `SectionKind` and a confidence). `Section::role`
stays as it was (the planner reads it), as the coarse energy role. In order, first rule wins:
breakdown or build where an event covers half the section (0.9); drop where a drop lands within
a bar of its start (0.9); intro and outro for the opening and closing material (the first and
last sections and any sections of the same repetition group next to them) unless the body
between repeats it (0.8); hook for the sections of the hook's group (0.7); bridge for material
heard once after the hook has come round twice (0.5); verse otherwise (0.5).

**The hook** (`TrackAnalysis::hook`). Among repetition groups with at least two sections and
no section labelled by an event, intro or outro: score = sections × how much is sung (the mean
vocal activity of its sections; 0.5 each when no source knows the vocals) × the loudness
percentile of its bars in the song. The best scoring group with a score above zero is the hook;
its occurrences are its sections (two hook sections in a row are two occurrences); its
strongest part is the loudest 8 bars (or the whole occurrence, if shorter) phrase-aligned in
steps of four bars from an occurrence's start. A song without repeating material, or whose
repeating material is never sung when the vocals are known, has no hook.

**Where vocals come from.** Labels and the hook are a function of what the analysis stores, so
they are made in the beat analysis without vocals and again when a set starts and an activity
source knows the vocals (`fill_activity`, AN-03), not stored back (the beat analysis cache keeps
its own key, ADR 0043).

**Not from stems yet.** The ticket asks for breakdowns from the drum and bass stems when
present. Events are made from our own split in both builds; with stems they would be
re-derived from the drums and bass activity per bar, but builds by rising density need the
signal, which a set's start does not have. Left for when the planner shows a need (the
fixture gates are met on our own split).

Analyzer version 10.

## Consequences

- Fixtures (`crates/dj-analysis/tests/events.rs`, 27 fixtures, model and DSP paths): every
  drop within a beat, builds and breakdowns within a bar at both ends, no false drop, labels
  94 % (DSP 90 %), hooks 17 of 18 with and without vocals (`docs/acceptance/m10.md`, AN-02 and
  AN-04).
- The margin between a kick alone and a kick with a bassline in the low band's floor is 5 dB on
  the fixtures; real music has no truth for it. Aggregate counts on the real set and items on
  the listening checklist stand in until the owner listens.
- Old analyses load (the new fields default to empty) and are redone by the version bump.

## Amendment (AN-06): who the song is by, and what it sounds like

Analyzer version 11. Identity and planner inputs, not analysis parameters: nothing here keys
the cache beyond the analyzer version.

- **Tags** (ADR 0011's hints, widened): title, artist, album, album artist, year (the first
  year a date tag names) and genre, besides the BPM and key hints; missing is unknown. A WAV's
  INFO chunk is read by symphonia 0.6.1 and then dropped by its reader, so a WAV's tags are
  unknown (a test notices when that changes).
- **Title words** (`dj_core::words`, `TrackAnalysis::title_words`): lower case; bracketed
  parts, a guest credit ("feat.", "ft.", "featuring") and a dash before a version word
  ("remaster", "edit", "version", "mix", …) removed; apostrophes dropped; an English stop list.
  From the title tag only: the analysis belongs to the audio (one cached analysis serves
  every copy of a file, and streamed and whole analyses must agree), so a file name never
  enters it. Without a title tag, a caller holding the path takes
  `dj_core::words::file_name_words` (the stem, underscores as spaces).
- **Sound character** (`dj_core::character::SoundCharacter`, `TrackAnalysis::character`):
  sixteen raw numbers from what the analysis already has: tempo folded to 80–160 BPM; the share
  of energy below 250 Hz, to 4 kHz and above (the engine EQ's bands); the percussive share;
  attacks per second; dynamic range (beats' loudness, 95th less 10th percentile); body level
  before normalisation; vocal share (filled at a set's start when a source knows the vocals);
  how fast the harmony changes (1 − cosine between consecutive bars' notes); swing (where the
  strongest off-beat attack falls); intro length to the first drums; tonalness; the meter;
  energy; energy spread across sections. `CharacterScale` scales them across the library being
  chosen from (mean and spread of each) and gives a distance over the values two songs both
  know. A spectral brightness was tried and dropped: on the key suite (one arrangement in
  several keys) it moved with the key's register by up to 2.7 spreads, more than it separated
  idioms. The planner's use of it (in place of the provisional energy number) is TX-10's.

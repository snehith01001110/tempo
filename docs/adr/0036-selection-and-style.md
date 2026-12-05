# ADR 0036: Choosing the next song; the style value

Status: Accepted (2026-12-04). M10 TX-10 (TR-13). Amends ADR 0014 (the planner's pair cost
and beam search) and ADR 0033 (variety and pacing); extends ADR 0035 (mashup partners in the
song choice) and ADR 0050 (where a song is left). Links between songs added by TX-11
(2026-12-05), below.

## Context

The planner chose the next song by a pre-score (tempo, key, a fixed energy arc) and then by
the cost of each candidate's best transition, inside a beam. The arc was one curve over the
set; the energy it was compared with was the analysis' single number. The style value
existed as `planner.variety.style`, fixed at 0.5, and scaled only the families' wow. On real
music the echo-out still carried 46 % of a set (V1, gate 40 %), mashup partners were next to
each other almost never (V8 0), and nothing measured how much of a song played (V5).

## Decision

**The style** is one number from 0 (regular) to 1 (funky): `planner.variety.style` in the
configuration, `POST /v1/style` (and the `style` command kind) during a set, in the status
(`style`), saved in `session.json` and in every transition record (`style`), and logged as a
command (`CommandKind::Style`), so a replay plays each transition at the style it had.
`PlannerConfig::styled` applies it once: every setting `planner.style` names takes its
value at the style, linear between `[at 0, at 1]` and the setting's own value at 0.5 (so
0.5 changes nothing). It moves:

| What | Setting | 0 | 0.5 | 1 |
|---|---|---|---|---|
| least play alone | `points.min_play_s` | 90 s | 60 s | 40 s |
| hooks heard before leaving | `points.hooks_heard` | 3 | 2 | 1 |
| share played an exit aims at | `selection.play_share` | 0.8 | 0.6 | 0.4 |
| where exits start without a hook | `selection.exit_from_fraction` | 0.6 | 0.5 | 0.4 |
| moment budget | `variety.moment_max_share` | 1 in 8 | 1 in 3 | 1 in 2 |
| largest pitch shift | `key.max_pitch_shift_semitones` | 1 | 1 | 2 |
| fastest tempo ramp | `tempo.ramp_max_change_per_bar` | 0.4 % | 0.5 % | 0.75 % |
| a wave's length / height | `energy.wave_songs` / `wave_height` | 5 / 0.05 | 4 / 0.15 | 3 / 0.25 |
| a stem technique's worth (V7) | `variety.stems_bonus` | 0 | 0.15 | 0.3 |
| a family new to the window (V3) | `variety.range_bonus` | 0 | 0.05 | 0.1 |
| mashup partners in the song choice | `mashup.partner_bonus` | 0 | 0.15 | 0.4 |
| wow | `variety.wow_weight` × 2 × style | none | as written | twice |

**The moment budget refuses.** A moment over the budget is refused while another option is
offered that is not a moment over the budget, not the plain crossfade and not predicted to
fail a gate (plan 1.3); before, it only cost `moment_over_budget_cost`, which the spread term
could outweigh (style 0 planned 18 % moments against a band of at most 12.5 %).

**Mashup passages are judged by the map.** The prediction no longer applies the analysed
keys' clash to a passage (the map compared the notes at the chosen shift; the audition still
hears S9 on the stems), and a passage's predicted hole may go `mashup.hole_allowance_lu`
(1 LU) over S1's gate before it counts as failing (the prediction ran 1.3 to 2.3 LU high on
the fixture passages, TX-07; every passage is auditioned before it plays). On the real
library every passage the planner could play had been predicted to fail one of those two.

Families with `planner.templates.<family>.min_style` above the style are never offered: the
reset from 0.5, the roll into a drop and the double drop from 0.25. The plain crossfade is
always offered. The moment budget's window grows to hold at least one moment (8 at style 0).

**V5's bands** (the median share of a song played, from its arrival's pivot to its
departure's, over its audible span; `dj_audit::set::song_length_band`): style below 0.25 at
least 60 %; 0.25 to 0.75 from 45 to 75 %; from 0.75 at most 60 %.

**Waves.** The target energy of the song at position `p` is the arc there plus
`−wave_height · cos(2π p / wave_songs)`: a trough at a wave's start, the peak half a wave
later, then the release. The arc's drop rule reads the waves too, so a release is not a
fault.

**Energy from the sound character** (AN-06). A song's energy in the set is its weighted rank
in the library by the analysis' energy (twice), drum density, percussive share, folded tempo
and low share (half), each ranked among the songs that have it, ties sharing their mean rank.
Ranks spread a library over the whole scale, so the waves' targets are met by real songs.

**A candidate is scored by its best available transition** (as before, inside the beam),
now with the set's spread, its range and its stems in the variety part, so the song choice
itself leans to songs that offer another family:

- *Spread* (V1): a family's share of the last `variety.spread_window` (20) transitions, this
  one counted, above `spread_share` (0.34) costs `spread_penalty` (4.0) per unit share.
- *Range* (V3): a family absent from a full window is worth `range_bonus`.
- *Stems* (V7): a stem technique played with both songs' stems is worth `stems_bonus`.
- *Partners* (TX-07): a pair whose mashup passage is playable and predicted clean is worth
  `mashup.partner_bonus` in the step's cost, whichever option then plays; partners also stay
  in the pre-score as before. The bonus is counted in the step's variety part, so a step's
  parts still add up to its cost.

Routes through half and double time and through a pitch shift count as before (the tempo
match folds 2:1; the key cost tries shifts up to the style's limit).

**Where a song is left.** An exit point's position score is how near it comes to
`play_share` of the song (from where its entry ended), halving at `play_share_tolerance`,
with a tenth for lateness, in place of lateness alone; the level part is unchanged. A song
too short for `min_play_s` still plays half of what is left alone (TX-12's short song).

**Determinism.** For a given library, seed, style and history the plan is the same; changing
the style clears the planner's pair cache, and a planner brought to a style from another
plans exactly as one made at it (`crates/dj-planner/tests/style.rs`).

## Consequences

- `PLANNER_VERSION` 13. Records before it have no style; a replay uses the configured one.
- New orders put pairs side by side that the prediction had misjudged: a synced transition's
  prediction now follows compile's beat clock (the tempo ramp; A's native time ran 0.4 s off
  at a 4 % gap over 32 beats) and its per-beat fader points, and times a roll as compile does.
  A blend whose outgoing song stops as the incoming body enters is predicted to fail S2 and
  no longer played (club fixtures: prediction error p90 for S2 2.1 to 0.7 dB).
- Session snapshots carry the style; older ones resume at the configured style.
- The show draws the slider later (SH-10): the API and status carry the value now.
- The planner held every track's full analysis; since PF-06 it keeps a summary per track and
  loads analyses through a fixed-size cache (ADR 0054).

## Links (TX-11, 2026-12-05)

**What a link is.** A small bonus off a candidate's step cost for something two songs share
or a move a DJ makes on purpose, among candidates whose transition is already clean.
`planner.links` holds one bonus per kind and one cap, `max_bonus` (0.12; the family penalty is
0.4, a tenth of the energy scale away from the arc costs 0.04). The largest kind that applies
is the link (ties in the order below), its bonus capped:

| Kind | When | Bonus | Words (at most five) |
|---|---|---|---|
| `title_word` | both titles share a word: AN-06's title words less stop words, version and edition words ("explicit": a fifth of one real library's titles carried it), plain function words, single letters and numbers (`dj_core::words::linking_words`) | 0.12 | the shared words |
| `double` | the same main artist twice in a row (`dj_core::words::main_artist`: lower case, guests cut), at most once in `double_every` (12) transitions and not when the artist played within artist separation before | 0.06 | the incoming song's artist tag, cut to five words |
| `era` | a third song in a row from one decade, a decade holding at most `era_max_share` (35 %) of the library's dated songs | 0.04 | the decade ("1980s") |
| `lift` | the incoming key one or two semitones above the outgoing one, both modes alike, as played (after pitch shifts), both keys at least 0.5 sure | 0.06 | "+1" or "+2", then both key codes |
| `contrast` | the last three songs alike (neighbours' sound characters, scaled over the library, at most `similar_max` 1.0 apart) and the incoming one far (`contrast_min` 1.6) | 0.06 | what changes most, two of: faster/slower, more/less bass, brighter/darker, more/fewer drums, more dynamic/flatter, busier/simpler harmony, more swing/straighter, more/less tonal, more energy/calmer |

The thresholds for "alike" and "far" are about the closest and farthest quarter of one real
library's pairs (107 songs: 25th percentile 0.97, median 1.23, 75th percentile 1.57). A sung
line naming the next title is not a link: sung words were not built (AN-07, ADR 0042).

**Clever never beats clean.** The bonus is given only when the option the pair would play is
predicted to fail no gate and is not risky (`Choice::risky`, within the safety margin of a
gate), and when its family is not over its share of the spread window (`spread_share`, this
transition counted): a link never pays for the technique the set already plays most (the
first real-music probe without this rule played 4 lifts and 3 contrasts, mostly echo-outs,
and its echo-out share rose from 39 to 45 %, over V1's 40 %). Otherwise the link is not
recorded. It is taken off the step after the technique is
chosen, so it never changes which technique a pair plays, only which song: a linked song wins
over another only when its step costs less than the bonus more. The bonus is the step's `link`
part (`CostParts::link`, zero or negative), so a step's parts still add up to its cost. The
same rule gives the same link in every place a step is made (the search, the techniques of
the next pair, the audition's options, a request, a skip), so an audition that swaps the
technique keeps the link when the new option is clean.

**Doubles and separation.** Artist separation is unchanged. When a double is allowed, the
best `double_candidates` (2) of the playing artist's songs by the pre-score are compared
besides the candidate pool; the pool is not changed, so a set without links is the set as
before.

**What links read** is in the track summary (ADR 0054): `title_words`, `year` and the sound
character without its vocal share (which filling the activity sets; the summary must not
depend on it). `TrackSummary::VERSION` 2: a library makes its summaries again on open.

**The record.** `TransitionSpec::link` (absent when none was used; records before TX-11 load
without it) says the kind and its words. The status's transitions (`TransitionView::link`),
the set log and the transition detail (through its spec) carry it, for the show's link caption
(SH-10). The audit counts links by kind in V8 (`link_title_word` is the plan's "link by
word", `link_lift` its "key lift").

**Determinism.** A link reads the summaries and the order played: the same library, seed,
style and history give the same links. `PLANNER_VERSION` 14.

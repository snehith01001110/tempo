# ADR 0035: Mashups: the map and the passage

Status: Accepted (2026-12-04). M10 TX-07. Extends ADR 0051 (techniques that use the stems),
ADR 0033 (families, wow) and ADR 0034 (audition and repairs); reads ADR 0025's EN-02 rule.

## Context

With stems (ADR 0051) a song's vocal can sing over another song's instrumental. Whether it
fits depends on the notes: a vocal over music in a clashing key is the failure everyone
hears. The planner had per-song keys only; nothing compared one song's vocal with another's
music beat by beat, and nothing said which songs are worth a long passage together.

## Decision

**The map.** For an ordered pair (V gives the vocal, I the instrumental), both with stems
(`dj_planner::mashup`, pure):

1. *Tempo.* I's tempo over V's, folded at 2 : 1, within `planner.mashup.max_stretch` (8 %,
   S12's limit); beyond `preferred_stretch` (5 %) it costs.
2. *Notes.* The stems layer (version 3) now keeps notes per beat for the vocal and for the
   bass and other stems summed (streaming chroma of each stem: 8192-point frames, hop 2048,
   65 to 2100 Hz, one byte per pitch class per beat). Over passages of V that start on a
   phrase and are mostly sung (`sung_share`), against passages of I that start on a phrase
   at body level, at every shift of I in −2..+2 semitones: the mean, over V's sung beats, of
   the correlation between V's vocal notes and I's shifted music notes on the beat that plays
   with it (the cosine of the notes less their mean over the twelve pitch classes). The plain
   cosine was tried first and dropped: real mixes spread over every pitch class, so on the
   real library its entries scored 0.62 to 0.98 and those in clashing keys (by the analysed
   keys) as high as those in compatible ones (median 0.82 against 0.82).
3. *Costs.* I's own vocal bleeds through its muted stem (`bleed_cost` times its sung share
   in the passage); a shift and a stretch beyond the preferred cost a little.
4. *Role.* V leaves (V is the outgoing song, A; its passage in its last part, I's in its
   first) or arrives (V is B; its passage early, I's while A still has time to play). An
   arriving vocal takes no shift: the shift is on I, and I is the outgoing song, which is
   never re-pitched while it plays.

The best passage per role is kept when it scores `min_score` (0.4) or more; the planner keeps
the best `partners` (3) per song and role. On the fixtures a fitting pair scores 0.88, the
same pair one semitone away 0.87 after its shift of −1, a tritone apart 0.21 (refused), and a
vocal arriving over a semitone-off instrumental (no shift allowed) below 0. On the real
library (107 songs, 11,342 ordered pairs, 3,585 roles with any passage) the median scores
0.22, one in a hundred 0.51; the odds that an entry's keys are compatible by the analysed
keys are three times those of all pairs from 0.4 and seven times from 0.5. The thresholds
follow: 242 entries from 0.4, partners from 0.5. The work per pair is bounded (at most
`max_starts` phrase starts per side, two lengths, five shifts): the whole map of the real
library took 0.6 s (about 0.05 ms a pair).

**Storage.** A library table, `mashup_pairs (vocal, music, version, inputs, fits)`, created
with the others (`CREATE TABLE IF NOT EXISTS`, as the library's other tables were added; the
library's schema version is unchanged). `inputs` digests the map's version
(`MASHUP_MAP_VERSION`), its configuration, both stems layers (separator, version, grid) and
what each side read from the analysis; a row with other inputs is computed again. Offline
commands build the map before planning (stored pairs read, the rest computed); the live
process builds it for the songs with stems at the start, and in the background
(`JobKind::MashupMap`, one heavy job among others, a pair at a time) for songs whose stems
arrive mid-set, handing the entries to the session as a logged command (`MashupFits`), so a
replay plans with the same map.

**The passage** (`TemplateKind::MashupPassage`, 16 or 32 of the vocal's bars, synced, both
songs' stems):

- *Outgoing:* from a phrase start of A's sung passage and of B's instrumental passage, B's
  drums and music rise over the first bar, A's instrumental leaves on its bar line, B's bass
  and low end come in on it; A's vocal sings over B's music to the end of the line it is in
  when the passage ends (at most two bars more), into an echo; B's vocal comes in on the next
  bar line. B is shifted by the map's shift for as long as it plays (as every pitch shift
  is).
- *Incoming:* at a point where A is between lines, A's vocal stays out; B's vocal alone
  arrives over A's instrumental for the passage, and B's instrumental takes over at its end.
- Never two vocals: the key part of the cost is 0, and S6 is predicted 0. The cost has a
  misfit term (`misfit_cost` times one less the score).

**One clip per song, no split.** EN-02's split puts a song's vocal on a deck of its own at
the song's own tempo. The passage keeps one clip per song with its stem lanes instead (as
ADR 0051's techniques do): the compiled set has one clip per song, and the timeline refuses
one song's vocal on two clips at once. The vocal's song keeps its tempo within the stretch
the synced clock already bounds (S12); the map refuses pairs whose tempos are further apart
than `max_stretch`. Recorded as the choice that keeps audio simplest; a split clip is the way
to stretch only the instrumental if real sets show the vocal's stretch is heard.

**Selection and wow.** The planner tells selection which songs are mashup partners of the
current one (`Planner::mashup_partners`): a partner whose best entry scores
`partner_score` (0.5) or more gets `partner_bonus` off its pre-score, the minimal hook TX-10
will weigh. A passage earns the family's wow (the variety term's credit) only when its score
clears `partner_score`.

**Audition.** A passage that fails S6 (two vocals over half a bar, stricter than the
ticket's 2 s) or S9 (key clash) is repaired first into an acapella bridge in the same
direction, then into a blend with a bass swap (`Repair::AcapellaBridge`, `Repair::Blend`).

## Consequences

- A stems layer of version 2 is measured again from the stored stems (the notes are new).
- Records and schemas gain the family name and `params.mashup` (bars, score); older records
  read as before.
- What a passage sounds like is not known from measurements: the listening item is in
  `docs/listening-checklist.md` (M10, TX-07).

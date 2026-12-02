# ADR 0022: The transition audit and its scorecard

Status: Accepted (2026-12-01).

## Context

Transitions on real songs dipped 10 to 21 dB and jumped back by up to 22 dB in half a second,
and no test noticed (docs/transitions/plan.md, section 2). The existing check took its
acceptable range from the level at the transition's own start, averaged over 3 s, and ran
only on club-shaped fixtures. Nobody working on this code can hear it, so "better" has to be
measured, and measured the same way every time.

## Decision

- **`dj audit <folder>`** plans a set, renders it as heard (with the limiter), and renders
  each song alone with its automation and without the limiter (`dj_engine::render_range`:
  any start sample, chosen clips, limiter on or off). It writes `audit.json`, `report.html`
  (loudness of the mix and of each song alone, bass bands, markers, scorecard, an audio clip
  per transition, worst first) and `clips/`.
- **Metrics live in `dj-audit`** as pure functions over curves measured every 100 ms
  (EBU R128 momentary and short-term loudness, a bass band below 150 Hz) and a 1 ms onset
  envelope (the rise of energy over a 10 ms window against the 10 ms before, so a bassline's
  ripple does not read as attacks). The scorecard and its gates are the plan's section 4:
  - S1 hole ≤ 3 LU below the quieter song's body level (70th percentile of its short-term
    loudness);
  - S2 jump ≤ 4 dB (8 dB for a declared drop): the mix's largest rise in momentary
    loudness over 0.5 s, from 1 s before the transition to 2 s after it, beyond the larger
    of the two songs' own largest rises over an equally long stretch just outside it (the
    outgoing song before, the incoming one after);
  - S3 and S4: the outgoing song left, and the incoming one arrived, within 4 LU of body
    level;
  - S5 two basslines at full level ≤ 1 beat;
  - S7 beat offset in synced techniques: at each of the outgoing song's beats where both
    songs are audible, each song's hit near the beat (within 50 ms; peaks within 5 ms are
    one hit; it must be 1.6 times stronger than anything else near the beat, or the beat is
    skipped), compared; the median over beats ≤ 12 ms and the worst bar's median ≤ 25 ms.
    Judged only when both songs' typical hit at the beat rises at least 6 dB over the 10 ms
    before it (`beat_hits_db` records it): soft or sparse percussion has nothing to align;
  - S8 downbeats in synced techniques;
  - S9 clashing keys audible ≤ 2 s;
  - S10 on the phrase;
  - S12 stretch and pitch.
  S6 and S11 (vocals) wait for stems.
- **Song "alone" renders**, not the mix, decide S3 to S9: they say what each song
  contributed, which the mix cannot.
- **The summary also describes the library's analysis**, in aggregate: tracks with steady
  drums, how many of them the planner may beat-sync and why not, and the spread of tempos.
- **Real music stays private.** The report names files; it is written under `target/`.
  Only the aggregate summary (`--summary`, no names) may be recorded in the repository.

## Changes

- **S7 (TR-04).** S7 first cross-correlated the two songs' onset envelopes bar by bar. On
  aligned audio (true beats within 1.5 ms through the timeline, hits within 2 ms in each
  song's render) it read 24 ms: with a bass-swapped song and a bassline's ripple in the
  envelope, the best lag matched unrelated events. It now compares each song's own hit at
  each beat, and skips beats where no single hit stands out. The real-music baseline in
  `docs/acceptance/m8.md` was taken with the old S7; its beat-offset count is too high.
- **S7 needs hits (TR-04).** On real music, half the synced transitions failed S7 by 30 to
  45 ms. In the worst, rendering each song alone showed the outgoing song's hits on its beats
  within 4 ms and the incoming song with no clear hits at all, during the blend or after it
  (rises of 3 to 8 dB, scattered by 50 ms): S7 compared a kick with noise. S7 now requires
  6 dB hits in both songs.
- **S2 counts what the transition adds (TR-10).** S2 was the mix's largest rise, judged
  against 4 dB. Songs swing more than that on their own: the M8 song fixtures by 14 dB within
  11 s (median), real songs by 5 to 7 dB, from beat to beat. On the real set 54 of the 89
  transitions with a jump over 4 dB rose no more than one of the songs did alone next to it,
  and on the songs all 6. The plan's concern was jumps the transition makes (a 22 dB jump back
  after a hole), so S2 is now the rise beyond the songs' own, with the same gate. The
  scorecard keeps the mix's rise and the songs' own (`mix_jump_db`, `own_jump_db`).

## Consequences

- A 44-minute set is audited in about 50 s on the development Mac.
- The planner's predictions (TR-09) are judged against these definitions; changing a
  definition is a change to this ADR.
- The audit renders through the same engine code as live playback, so it measures what is
  played, not a model of it.

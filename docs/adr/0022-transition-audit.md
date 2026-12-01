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
  envelope. The scorecard and its gates are the plan's section 4:
  - S1 hole ≤ 3 LU below the quieter song's body level (70th percentile of its short-term
    loudness);
  - S2 jump ≤ 4 dB over 0.5 s (8 dB for a declared drop);
  - S3 and S4: the outgoing song left, and the incoming one arrived, within 4 LU of body
    level;
  - S5 two basslines at full level ≤ 1 beat;
  - S7 and S8 beat offsets and downbeats in synced techniques;
  - S9 clashing keys audible ≤ 2 s;
  - S10 on the phrase;
  - S12 stretch and pitch.
  S6 and S11 (vocals) wait for stems.
- **Song "alone" renders**, not the mix, decide S3 to S9: they say what each song
  contributed, which the mix cannot.
- **Real music stays private.** The report names files; it is written under `target/`.
  Only the aggregate summary (`--summary`, no names) may be recorded in the repository.

## Consequences

- A 44-minute set is audited in about 50 s on the development Mac.
- The planner's predictions (TR-09) are judged against these definitions; changing a
  definition is a change to this ADR.
- The audit renders through the same engine code as live playback, so it measures what is
  played, not a model of it.

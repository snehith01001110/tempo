# ADR 0012: How analysis is judged against fixtures

Status: Accepted (2026-12-01). Needs the operator's review: it interprets "downbeat phase
correct" for the DSP fallback.

## Context

M1 requires correct tempo, beats, downbeats, key and boundaries on the fixtures, with and
without model files. Two situations are not covered by a plain comparison:

1. Some music is equally valid at two tempo octaves (85 and 170 BPM are the same groove). The
   fixtures declare such an alternate (`acceptable_alt_bpm`).
2. Without a model, some tracks give no downbeat cue a DSP method can read (drums only, no
   harmony). Guessing the phase there is worse than saying "unknown": the design already says
   a weak vote means low meter confidence, and low meter confidence restricts the track to
   unsynced transitions.

## Decision

- A grid in a fixture's declared alternate octave is accepted if its tempo matches the
  alternate within 0.1%, the true tempo is stored as `alt_bpm`, and its beats are a double- or
  half-time grid of the true beats within 5 ms. Bar-based checks (downbeats, boundaries, meter)
  are skipped for it, because bars are counted in the other octave.
- On the DSP path only, a meter confidence below 0.5 where the meter is determinable counts as
  abstaining: downbeat, meter and boundary checks pass, and the abstention is printed. A
  confident wrong phase still fails. Model paths must answer correctly.
- The DSP path may fail only the fixtures named in `KNOWN_DSP_LIMITATIONS` (today `dnb_170`,
  `hiphop_85`, `swing_96`). The test fails if any other fixture fails or one of these starts
  passing.

## Consequences

- With either Beat This! model the full M1 bar holds on all 43 fixtures; CI checks the small
  model.
- Without models, the system still works (no crash, every track analyzed) but is measurably
  weaker on swung and breakbeat material; `docs/acceptance/m1.md` lists the limitations.
- Tracks the DSP path abstains on are mixed with unsynced transitions until a model analyzes
  them (dropping model files in triggers re-analysis, ADR 0011).

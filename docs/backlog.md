# Backlog

Agreed work that is not scheduled into a milestone yet, or is scheduled later but must not be
forgotten.

| Item | Why | Where decided | When |
|---|---|---|---|
| macOS AudioToolbox `Decoder` for AAC, HE-AAC and ALAC with gapless trimming | Store-bought tracks are often `.m4a`; symphonia decodes AAC-LC only, without gapless | ADR 0009 | after M1 |
| Upstream a `reserve` for Signalsmith Stretch's `peaks` vector | `process()` can grow it; today a warm-up and a heap-growth test cover it (ADR 0013) | ADR 0013 | before M4 soak |
| Generate a third-party notices file for release builds | MIT/Apache/BSD attribution; MPL-2.0 source availability (symphonia) | ADR 0002 | before first release |
| Legal review of Beat This! training-data note | Upstream leaves the assessment to users | ADR 0002, 0005 | before first release |
| Key model follow-up 1: retrain S-KEY on audio we have rights to | Better key accuracy than templates | ADR 0004 | unscheduled |
| Key model follow-up 2: evaluate permissively licensed key models (e.g. OpenKeyScan, MusicalKeyCNN); check weight license and training data first | Better key accuracy than templates | ADR 0004 | unscheduled |
| A small annotated set of real tracks (user-supplied, never committed) for analysis reports | Fixtures say little about real music | ADR 0007 | before relying on analysis at an event |
| DSP fallback on swung and breakbeat material (`dnb_170`, `hiphop_85`, `swing_96`) | Pass with a model, not without | ADR 0012 | unscheduled |
| A lock so only one `dj analyze` runs per library | A second concurrent run would re-queue the first run's in-flight jobs | ADR 0011 | before M4 (the live process also runs workers) |
| Section roles (intro/low/high/outro) are heuristic and untested against fixtures | The planner relies on them (cues, body-overlap cost) | ADR 0008 | before relying on real libraries |
| Loudness after normalization in selection: a quiet master capped at +12 dB still drops about 10 LU against its neighbour | Measured on `quiet_122`; the transition passes its band but the set has a level step | ADR 0014 | unscheduled |
| Model the effect of EQ kills and filter sweeps in fade prediction (per-band loudness in the analysis) | Fade margins are conservative because spectra are unknown | ADR 0014 | unscheduled |
| Express (skip) variants are defined but only exercised from M4 | Templates take `express`; skip windows arrive with live playback | ADR 0014 | M4 |
| Stem separation with weights cleared for commercial use | Vocal-aware transitions | ADR 0002 | M6 (interfaces only) |

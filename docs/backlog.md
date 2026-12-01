# Backlog

Agreed work that is not scheduled into a milestone yet, or is scheduled later but must not be
forgotten.

| Item | Why | Where decided | When |
|---|---|---|---|
| macOS AudioToolbox `Decoder` for AAC, HE-AAC and ALAC with gapless trimming | Store-bought tracks are often `.m4a`; symphonia decodes AAC-LC only, without gapless | ADR 0009 | after M1 |
| Test a macOS malloc-zone counter for the render loop; if it also catches Rust allocations, drop `assert_no_alloc` | One mechanism that also sees C/C++ allocations | ADR 0001 | M2 |
| Check whether `signalsmith-stretch` allocates inside `process()` | Real-time safety of the stretcher | ADR 0001 | M2 |
| Generate a third-party notices file for release builds | MIT/Apache/BSD attribution; MPL-2.0 source availability (symphonia) | ADR 0002 | before first release |
| Legal review of Beat This! training-data note | Upstream leaves the assessment to users | ADR 0002, 0005 | before first release |
| Key model follow-up 1: retrain S-KEY on audio we have rights to | Better key accuracy than templates | ADR 0004 | unscheduled |
| Key model follow-up 2: evaluate permissively licensed key models (e.g. OpenKeyScan, MusicalKeyCNN); check weight license and training data first | Better key accuracy than templates | ADR 0004 | unscheduled |
| A small annotated set of real tracks (user-supplied, never committed) for analysis reports | Fixtures say little about real music | ADR 0007 | before relying on analysis at an event |
| DSP fallback on swung and breakbeat material (`dnb_170`, `hiphop_85`, `swing_96`) | Pass with a model, not without | ADR 0012 | unscheduled |
| A lock so only one `dj analyze` runs per library | A second concurrent run would re-queue the first run's in-flight jobs | ADR 0011 | before M4 (the live process also runs workers) |
| Section roles (intro/low/high/outro) are heuristic and untested against fixtures | Not an M1 criterion; the planner (M3) will rely on them | ADR 0008 | M3 |
| Stem separation with weights cleared for commercial use | Vocal-aware transitions | ADR 0002 | M6 (interfaces only) |

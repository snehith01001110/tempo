# Backlog

Agreed work that is not scheduled into a milestone yet, or is scheduled later but must not be
forgotten. The last column names the M10 ticket that takes the row (`docs/m10/plan.md`
section 6); a row leaves this file when its ticket is done.

| Item | Why | Where decided | When | M10 |
|---|---|---|---|---|
| macOS AudioToolbox `Decoder` for AAC, HE-AAC and ALAC with gapless trimming | Store-bought tracks are often `.m4a`; symphonia decodes AAC-LC only, without gapless | ADR 0009 | after M1 | RL-01 |
| Upstream a `reserve` for Signalsmith Stretch's `peaks` vector | `process()` can grow it; today a warm-up and a heap-growth test cover it (ADR 0013) | ADR 0013 | unscheduled (soak clean with the warm-up) | Not in M10: a message to another project, owner only (`plan.md` section 8) |
| Generate a third-party notices file for release builds, covering Rust crates and the UI's JavaScript bundle | MIT/Apache/BSD attribution; MPL-2.0 source availability (symphonia) | ADR 0002, ADR 0020 | before first release | RL-03 |
| Legal review of Beat This! training-data note | Upstream leaves the assessment to users | ADR 0002, 0005 | before first release | Owner (`plan.md` section 8); RL-02 prepares the record and the fallback |
| Key model follow-up 1: retrain S-KEY on audio we have rights to | Better key accuracy than templates | ADR 0004 | unscheduled | Not in M10 (stays unscheduled) |
| Key model follow-up 2: evaluate permissively licensed key models (e.g. OpenKeyScan, MusicalKeyCNN); check weight license and training data first | Better key accuracy than templates | ADR 0004 | unscheduled | AN-05 (a time-boxed check) |
| A small annotated set of real tracks (user-supplied, never committed) for analysis reports | Fixtures say little about real music | ADR 0007 | before relying on analysis at an event | Owner (`plan.md` section 8); AN-05 uses key tags where files carry them |
| DSP fallback on swung and breakbeat material (`dnb_170`, `swing_96`) | Pass with a model, not without | ADR 0012 | unscheduled | RL-02 (the fallback if the beat model cannot ship) |
| A lock so only one `dj analyze` runs per library | A second concurrent run would re-queue the first run's in-flight jobs | ADR 0011 | unscheduled (the live process runs workers at start-up) | GW-06 |
| Section roles (intro/low/high/outro) are heuristic and untested against fixtures | The planner relies on them (cues, body-overlap cost) | ADR 0008 | before relying on real libraries | AN-02 |
| Loudness after normalization in selection: a quiet master capped at +12 dB still drops about 10 LU against its neighbour | Measured on `quiet_122`; the transition passes its band but the set has a level step | ADR 0014 | unscheduled | TX-01 |
| Model the effect of EQ kills and filter sweeps in fade prediction (per-band loudness in the analysis) | The transition predictor leaves them out (ADR 0023): quick blends and filter fades are predicted shallower than they are | ADR 0014, ADR 0023 | M8 (TR-09 follow-up) | AN-01, TX-01 |
| Watch the library during `dj play`: a track dropped in mid-event becomes mixable when background analysis finishes | `dj play` analyzes at start-up only | brief, ADR 0011 | unscheduled | PF-03 |
| API authentication and rate limits before guests use it | The API binds to localhost and trusts its callers | ADR 0016 | before guest requests | RL-05: a token per start and a rate limit (ADR 0019 amended); per-device tokens and TLS for guests beyond loopback stay open |
| Idempotency across restarts (rebuild keys from `commands.jsonl`) | A client retrying across a crash could apply a command twice | ADR 0016 | unscheduled | GW-06 |
| Exercise `CpalOutput` device loss on real hardware | Unit tests use the mock device; reopen logic is untested against CoreAudio | ADR 0015 | before an event | GW-06 (simulated); owner (the real test, `plan.md` section 8) |
| Stem separation with weights cleared for commercial use | Vocal-aware transitions; every interface is in place (ADR 0017) | ADR 0002, ADR 0017 | when such weights exist | ST-06 (a seat for a licensed splitter); owner (a vendor or cleared weights) |
| Wire a separator into `dj analyze` (store with `FsStemStore`, fill vocal activity) and load stems in `dj play` | Waits for the separator | ADR 0017 | with the separator | ST-01 to ST-05 |
| Feedback loop: a record and id for every transition, live rating with reasons, signals, live measurement, report, benchmark (FB-01 to FB-08) | The owner judges transitions by ear in the console; ratings must be tied to what was played and turn into numbers | `docs/host/plan.md` | M9, first | Done in M9 |
| Host UI: room display and control screen, with waveforms, the decision shown and steered (HU-01 to HU-23) | The console shows text only; the host needs to see the songs being chosen and aligned | `docs/host/plan.md` | M9, after the feedback tickets; stems (HU-22) after TR-07 | Done in M9 except HU-22's engine half: ST-04, SH-10 |
| A guest page for rating transitions, guest ratings kept apart from the host's | Users rate too, later; the feedback API and files leave room | `docs/host/plan.md` 3.5, ADR 0016 | after API authentication | Not in M10 (`plan.md` section 10) |
| Tune the planner automatically from ratings | Too few ratings to learn from yet; a report and a benchmark come first | `docs/host/plan.md` D3 | after a few hundred ratings | Not in M10 (`plan.md` section 10) |
| Rename the state directory (`~/Library/Application Support/dj`) to the product's name, with a migration that moves the library, set logs and ratings | The name lives in one constant (`dj_core::PRODUCT_NAME`, `ui/src/product.ts`); the directory keeps `dj` so nothing made so far is stranded | ADR 0041 | when a name is cleared | Opened by RL-04 |

# Backlog

Agreed work that is not scheduled into a milestone yet, or is scheduled later but must not be
forgotten. M10 (`docs/m10/plan.md`) took every row it could and removed it when its ticket
was done; the rows it left open and the work it opened are below. The last column says where
the row came from. Numbers and causes are in `docs/acceptance/m10.md` ("Summary", "Not met").

## Carried over

| Item | Why | Where decided | When | From |
|---|---|---|---|---|
| Upstream a `reserve` for Signalsmith Stretch's `peaks` vector | `process()` can grow it; today a warm-up and a heap-growth test cover it (ADR 0013) | ADR 0013 | unscheduled (soak clean with the warm-up) | Owner only: a message to another project (`plan.md` section 8) |
| Legal review of the Beat This! training-data note | Upstream leaves the assessment to users; the sellable build ships the model | ADR 0002, 0005 | before first release | Owner (`docs/release/questions-for-counsel.md`); RL-02 recorded the provenance and the DSP fallback's numbers |
| DSP fallback on swung and breakbeat material (`dnb_170`, `swing_96`) | Passes with a model, not without; the fallback if the beat model cannot ship (RL-02: 27 % of real tracks fit for beat-matching without the model, 76 % with) | ADR 0012 | before a release without the beat model | RL-02 measured it; the weak spot was not worked |
| Key model follow-up 1: retrain S-KEY on audio we have rights to | Better key accuracy than templates (AN-05 found no permissively licensed weights to adopt) | ADR 0004 | unscheduled | M9 |
| A small annotated set of real tracks (user-supplied, never committed) for analysis reports | Fixtures say little about real music; the owner's folder has no key tags, so key agreement on real music is unmeasured (AN-05) | ADR 0007 | before relying on analysis at an event | Owner |
| Per-device tokens and TLS for guests beyond loopback | RL-05 put a token per start and a rate limit on the local API; guests need more | ADR 0016, 0019 | before guest requests | RL-05 |
| Exercise `CpalOutput` device loss on real hardware | GW-06 drives the reopen logic with a simulated loss; a real unplug is untested | ADR 0015, 0044 | before an event | Owner (`docs/listening-checklist.md`) |
| Stem separation with weights cleared for commercial use, or a licensed splitter | The sellable build has no splitter that plays audio; the seat is built (ST-06) | ADR 0024, 0045 | when the owner signs with a vendor | Owner (`docs/release/stem-vendors.md`) |
| A guest page for rating transitions, guest ratings kept apart from the host's | Users rate too, later | `docs/host/plan.md` 3.5 | after guest authentication | Not in M10 (`plan.md` section 10) |
| Tune the planner automatically from ratings | Too few ratings to learn from; no feedback log existed during M10 | `docs/host/plan.md` D3 | after a few hundred ratings | Not in M10 (`plan.md` section 10) |
| Rename the state directory (`~/Library/Application Support/dj`) to the product's name, with a migration | The name lives in one constant (`dj_core::PRODUCT_NAME`, `ui/src/product.ts`); the directory keeps `dj` so nothing made so far is stranded | ADR 0041 | when a name is cleared | RL-04 |

## Opened by M10

| Item | Why | Where decided | When | From |
|---|---|---|---|---|
| A set that leaves out a song that fits nothing, instead of playing it in the last transitions | Most of the personal build's misses of the 95 % target (455 of 480 at styles 0.5 and 1) are one quiet, beatless entry left to a set's end | ADR 0036 | next transitions work | TX-13 |
| Audition: bodies from the whole clip, S7 over the audit's beats, the render on the audit's meter grid | Audition and audit disagree on about 10 of 480 transitions (beat offsets, entries, holes, S2 by 0.5 to 0.9 dB, S16 landings 2.1 to 2.4 LU below body) | ADR 0034 | next transitions work | TX-04, TX-05, TX-13 |
| Variety terms for the audition's repairs and candidates, and a range term (V3) | Repairs choose by table and cost, so they fall back to echo-outs; V1 over 40 % at styles 0 and 0.5, V2 runs at every style, V3 4 at style 0 and 0.5 on real music | ADR 0033, 0034 | next transitions work | TX-04, TX-03, TX-13 |
| Stem forms of the unsynced families, and a stem term in the variety cost | V7 36 to 38 % at style ≥ 0.5 (gate 40 %): stem families are synced and many pairs are not beat-matchable | ADR 0051 | next transitions work | TX-06 |
| Mashup partners weighed in the song choice itself | 7 mashup passages in 960 transitions at style ≥ 0.5 with stems (V8 asks one in ten where the map has a pair) | ADR 0035, 0036 | next transitions work | TX-07, TX-13 |
| Drop swap and double drop on real music | Never played: few songs have a labelled drop with a build, and those few are rarely within tempo reach of each other | ADR 0053 | when the library or the drop analysis allows | TX-09, TX-13 |
| The loop-in's alignment judged on its own (the loop against A's grid) | S7 is not judged when the loop is B's drums stem with its low end cut | ADR 0052 | next transitions work | TX-08 |
| A skip into a short song: leave the song time of its own | A filter fade into a 78 s song enters 4.2 to 5.4 LU below body and the next transition begins at once; a skip in a tease's gap waits for B's real entry | ADR 0026, 0036 | next transitions work | TX-12 |
| The vocal-only echo-out on a split clip of A's vocal | Stays on A's deck: a split clip is refused while A's own clip plays its vocal | ADR 0025, 0051 | with stem techniques | TX-06 |
| Why one echo-out measures up to 0.32 dB apart alone and in the set | Not traced | ADR 0022 | unscheduled | TX-09 |
| Four decks with stems and effects inside the block budget, and why it got worse | Worst block 30 % (gate 25 %) on 2026-12-03, about one block in 60,000 over a quarter. At FIN-01 (b054779, load 1 to 6): 39 to 42 %, p99 about 755 µs (was 229 to 239), 13 to 17 % of blocks over a quarter, every deck about 125 µs outside its stretcher in the slowest blocks (was 30 to 60). Find what changed first (bisect with `dj bench engine --engine-minutes 3`), then the single heavy blocks | ADR 0038, 0046 | before four-deck techniques play live at an event | EN-04, PF-05, EN-03 |
| Playing memory, steady, back over 400 MB | PF-04 closed it at 353 MB steady, 532 MB peak; at FIN-01 429 and 449 MB steady, 602 and 551 MB peak (`dj bench playback`, load 1 to 6). Not traced | ADR 0037, 0049 | next performance work | FIN-01 |
| Start-up at 5,000 tracks under 5 s | 5.9 s (6.4 s at FIN-01): about 3.5 s is the planner's first choice, 75 % of it `predict`; changing it changes what is chosen, so it needs the feedback benchmark | ADR 0054 | with planner work | PF-06 |
| Analysis throughput ≥ 8 tracks a minute | 6.2 with the default workers: the beat model is CPU-bound; a smaller model input changes beats (an analyzer version) | ADR 0037 | re-measure on a quiet machine first | PF-02 |
| `scripts/perf` under 15 minutes, and two runs that agree | One baseline run took 39 minutes under load; the dry run's took about 38 | `docs/m10/1-groundwork-performance.md` | unscheduled | PF-01 |
| Measure replan p99 on the control thread and warm start at 107 tracks | Budgets of PF-01 (≤ 100 ms, ≤ 2 s) never measured; warm start was measured at 12 tracks (0.8 to 0.9 s) | `docs/m10/1-groundwork-performance.md` | next performance work | PF-01, FIN-01 |
| A streamed resampler for separation of files not at 44.1 kHz; SCNet's host code | Separation peaks at 1.37 GB at 15 minutes for 44.1 kHz files; other rates are resampled whole. SCNet loads on rten but cannot be selected | ADR 0024 | with stems work | ST-02 |
| Drums from our own split; events re-derived from the drum and bass stems; notes per stem | `has_beat` derives from drums only with stems; a chroma per stem needs the stem whole or a streaming chroma | ADR 0032, 0043 | with analysis work (an analyzer version) | AN-02, AN-03, AN-05 |
| The background job separating a whole folder behind a set | 32 to 104 s a song (1 to 3 hours for 107); under heavy load it separates the playing track even when its exit is too near to use it | ADR 0043 | with stems work | ST-04 |
| The measurer of played transitions renders only the window | Needs the body level stored per song first, or scorecards change | ADR 0037 | with analysis work | PF-04 |
| Ogg Vorbis windows and stems tested | No Vorbis encoder on the Mac or the runner; the format goes through the same paths, untested | ADR 0037 | when an encoder is available | PF-04, ST-03 |
| AAC and ALAC windows seek instead of decoding from the start | The system decoder's seeking was not proved identical, so a window decodes from the start and discards | ADR 0039 | unscheduled | PF-04, RL-01 |
| The display's frame budget failed once inside the end-to-end suite (draw p95 14.6 ms) | Not reproduced in two full runs; the test now records the renderer and the governor's level, so a repeat will say which | ADR 0031 | when it repeats | SH-10, SH-11 |
| Draw a reverb's tail after the fader closes, and a spin-back's backward part | The show does not draw either today | ADR 0031 | with show work | SH-10 |
| Sung words | Whisper base 25 % and small 40 % title hits (bar 50 %), small 1.9 GB (bar 1 GB); not built; if ever built, they stay local | ADR 0042 | if a model clears both bars | AN-07 |
| `scripts/release --dry-run --out <relative dir>` fails steps 6 and 8 | The npm steps run inside `ui/` and write to `$out`, which a relative path then misses, so "npm run licenses" and "npm run audit" report FAIL although both pass; the fixture gates' test runs in `crates/dj-cli/` and cannot find the relative engine path (FIN-01, with `--out target/…`); the default `--out` is absolute and not affected | ADR 0048 | next change to the script | FIN-01 |
| `scripts/eval-real --style 0` reads `0` as a seed list | The script takes a bare number as the old seed-list form, so `--style 0`, `--style 0.5` and `--style 1` set the seeds and pass `--style` without a value; `--style=0` works | `scripts/eval-real` | next change to the script | FIN-01 |
| A second real-music run of the GW-04 protocol, to show two runs give the same aggregate | Run once under load; the fixture audit's second run was byte-identical | GW-04 | next quiet machine | GW-04 |

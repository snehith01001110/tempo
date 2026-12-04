# M10 tickets 1: groundwork and performance

Read `plan.md` first. GW tickets make a baseline that can be trusted. PF tickets make the
software fit a Mac with 8 GB. File references are to commit e866fb9.

## Budgets

These are the numbers PF-01 enforces. "Dev Mac" is the M5 Pro this was measured on. There is
no 8 GB Mac to test on, so memory budgets are absolute (they must hold on any Mac) and time
budgets on the dev Mac are set at half of what the base Mac may take.

| Area | Budget | Today |
|---|---|---|
| Idle, no folder | ≤ 50 MB | 10 MB |
| Playing, no stems, 4-minute tracks | ≤ 400 MB steady, ≤ 600 MB peak | 542 steady, 878 peak |
| Playing with stems | ≤ 1.2 GB steady, ≤ 1.5 GB peak | not built; 1.65 to 3 GB as designed |
| Analysis | ≤ 700 MB per worker at any track length up to 15 minutes; ≤ 1.5 GB in all while a set plays | 1.1 to 2.1 GB per worker |
| Everything the app runs while a set plays (engine, one heavy job) | ≤ 2.7 GB | not bounded |
| Analysis throughput, full model, nothing playing | ≥ 8 tracks a minute on the dev Mac (stands for ≥ 2 on the base Mac) | 4.9 |
| Warm start to first audio | ≤ 2 s at 107 tracks, ≤ 5 s at 5,000 | 1.1 s at 12 |
| Cold start to first audio | ≤ 30 s on the dev Mac | 142 s for 12 tracks |
| Start-up memory at 5,000 tracks / 20,000 tracks | + ≤ 150 MB / + ≤ 400 MB | + 0.8 GB / + 3.1 GB |
| Separation | ≤ 60 s and ≤ 1.5 GB a song on the dev Mac; ≤ 100 MB a song on disk | spike: 35 s, 0.92 GB; 339 to 369 MB on disk |
| Render block (2,667 µs allowed) | worst ≤ 25 % on the dev Mac over 30 minutes with stems, four decks and effects | 27 % with two decks |
| Replan on the control thread | ≤ 100 ms p99 | 9.5 ms mean at 107 tracks |
| Audition of one transition (TX-04) | ≤ 6 s of CPU for four candidates on the dev Mac | 3.2 CPU-s median, 5.6 worst (`dj bench audition`, load 31 to 35) |
| Show: draw time p95 / frame interval p95 at 3456 × 2234 | ≤ 6 ms / ≤ 17.5 ms | not built |

## A. Groundwork

#### GW-01 · Record the decisions; retire what they replace · S

**Do.**
- Start `docs/acceptance/m10.md` with the decisions table of `plan.md` section 1 by reference,
  and the headings each track will fill: baseline, per-ticket records, "Not met".
- `AGENTS.md`: add M10 to the milestone list with a pointer to `docs/m10/plan.md`; add
  `docs/m10/` to the layout. Do not change any rule yet: each rule changes in the ticket that
  earns it (ST-01 the licensing line, SH-01 the host UI line, GW-04 the "never a default"
  wording).
- At the top of `docs/transitions/plan.md` and `docs/host/plan.md`, add a short note: which
  tickets are done, and that the open ones continue in `docs/m10/` under the ids in `plan.md`
  section 6.
- `docs/backlog.md`: mark each row with the M10 ticket that takes it (`plan.md` section 6).
- `docs/adr/README.md`: reserve rows for 0024 and 0025 (marked "to be written in M10").

**Done when.** The four documents agree with `plan.md`; no code changed; CI state unchanged.

#### GW-02 · CI green again · M

**Why.** `main` has been red on CI since 61ffd9d: `dj-analysis --test mix_map`,
`endings_and_intros_match_the_truth` (the intros of `swing_96` and `hiphop_cold_90`) fails on
the `macos-26` runner and passes on the dev Mac. Nothing after this can be trusted while CI is
red.

**Do.**
- Read the failing run's log (`gh run list --branch main`, `gh run view <id> --log-failed`):
  the measured values against the expected ones.
- Find the cause. Candidates, in the order to try: a threshold with the measured value on its
  edge; thread count (run the test with one thread and with many); a float difference between
  CPUs (compare intermediate values printed from both machines by a temporary diagnostic test
  pushed to a branch).
- Fix the analyzer, never the fixture. If the value sits on a threshold's edge, the fix is to
  make the decision robust (a margin, or a better feature), not to move the threshold until
  this one case passes.
- While there: make every other job's state visible. The frame-budget job reports without
  enforcing (d8a0742); leave that.

**Done when.** Three CI runs in a row on `main` are green. The test passes on the dev Mac with
`RAYON_NUM_THREADS=1` and unset. The cause is written in `docs/acceptance/m10.md` and the
backlog row is removed.

#### GW-03 · Scorecard additions in the audit · M

**Do.** Implement `plan.md` section 4 in `dj-audit`.
- S16 and S17 as metric functions with unit tests on synthetic signals, like S1 to S12. They
  report "not applicable" until techniques declare moments (TX-02) and clips can jump (EN-01).
- S6 and S11: remove the hard-coded "none" (`crates/dj-audit/src/metrics.rs`, at the two
  places that return it) and compute them from vocal activity when the audit is given any,
  with fixture truth as the first source (the fixtures emit exact vocal stems and lines).
- The set scorecard V1 to V8 as a second block in `audit.json`, in `report.html` and in the
  aggregate `scripts/eval-real` prints. V5, V7 and V8 report "not applicable" until their
  tickets land. A technique's family is its template name for now.
- A **cause table** for technique choice, from the decision trace: for each transition, the
  cheapest candidate of every other family and what made it lose (tempo gap, key clash or
  unknown key, no phrase point, predicted hole, predicted jump, base cost). Aggregate counts
  only in the printed summary. This is what TX-01 and TX-03 work from.
- Amend ADR 0022.

**Done when.** Unit tests cover each new metric with a hand-computed value. The fixture audit
prints V1 to V4 and V6 and the cause table. The M8 acceptance test still passes unchanged
(the new set gates are reported, not yet asserted: TX-03 turns them on).

**Touches.** `crates/dj-audit/src/metrics.rs`, `run.rs`, the report; `scripts/eval-real`.

#### GW-04 · One evaluation protocol, and today's baseline · M

**Do.**
- `scripts/eval-real` and `scripts/feedback-replay`: when `DJ_EVAL_MUSIC` is unset, read the
  folder from the first line of `~/.config/dj/eval-music`; when `DJ_FEEDBACK_HOME` is unset,
  from `~/.config/dj/feedback-home` if that file exists. Print which source was used, never
  the path. With neither, fail as today. Update the wording in `AGENTS.md` ("never a default
  in the repository; a file under `~/.config/dj/` on the owner's Mac may name them").
- Fix the protocol every later ticket uses: seeds 1 to 5; `DJ_HOME` under `target/eval/home`;
  the full beat model; output under `target/eval/<date>-<label>/`; the printed aggregate is
  the only thing copied into docs. `--style` is passed through when TX-10 exists.
- `scripts/eval-real --compare <older run>` prints before and after side by side.
- Run it, and the fixture audit at three seeds, and record both aggregates in
  `docs/acceptance/m10.md` as the M10 baseline: per-transition gates, V1 to V4 and V6, the
  cause table, S15, technique counts.
- If a feedback log is available, run `scripts/feedback-replay` and record its aggregate too.

**Done when.** The baseline is written down, and running the script twice on the same commit
prints the same aggregate (determinism; if it does not, that is a bug to fix before going on).

#### GW-05 · The soak that failed on four-minute tracks · M

**Why.** During planning, `dj soak` on twelve 4-minute tracks made by looping fixtures ended
with its own verdict FAIL: 53 plan errors and 12.3 s of quiet. The fixture soak passes. The
looped files have silent seams, which may be the whole cause, or may be hiding a real fault
that only longer tracks show.

**Do.**
- Reproduce. The set and the log are in `target/perf-audit/` on the dev Mac (`soak.txt`); if
  they are gone, build long tracks properly: give `dj-fixtures` a way to render a fixture at a
  chosen length (more bars of the same song, no seams), which PF-01 needs anyway.
- Run the soak on properly generated 4-minute tracks. If it passes, the seams were the cause:
  then make sure a song with a short silent gap in its middle cannot cause plan errors or
  dead air (a fixture with a 0.3 s gap, a test), because real files have such gaps.
- If it fails, find the first plan error, fix the cause, add a regression test.

**Done when.** `dj soak` passes on a set of twelve 4-minute tracks and on a set that includes
the gap fixture; the cause is written down.

#### GW-06 · Hardening from the backlog · M

**Do.**
- **One analysis per library.** A lock so a second `dj analyze` (or a second live process)
  on the same library waits or exits with a clear message instead of re-queueing the first
  one's jobs (ADR 0011).
- **Idempotency across restarts.** Rebuild the idempotency keys from `commands.jsonl` at
  start, so a client retrying across a crash cannot apply a command twice (ADR 0016).
- **Device loss, simulated.** Extend the mock device so it can fail and return mid-set the way
  CoreAudio reports a lost device; drive `CpalOutput`'s reopen logic through it in a test. The
  test on real hardware stays with the owner (`plan.md` section 8).
  Builds on ADR 0044 (the owner's Bluetooth report, done first): `MockOutput` already opens
  through `choose_format` and `DeviceAdapter`, and has `switch_device` and `lose_device`;
  `CpalOutput`'s reopen is paced by `ReopenPacing`. Drive those rather than a second path.

**Done when.** A test for each; the randomized command test and the soak stay clean.

## B. Performance

#### PF-01 · `dj bench` and the budgets · M

**Why.** The audit's numbers came from a throwaway probe. They need to be one command so
every later ticket can show it did not make things worse.

**Do.**
- `dj-fixtures` renders a fixture at a chosen length (GW-05). `dj bench` builds its own set
  under the output folder: twelve 4-minute tracks in the formats the audit used (MP3, AAC,
  FLAC), and one 10-minute and one 15-minute track.
- `dj bench <what> --out target/perf/<label>` with these parts, each writing to `bench.json`:
  - `playback`: `serve --mock` for 230 s with two skips; RSS idle, steady and peak (sampled
    from outside the process); block-time histogram; underruns; major page faults of the
    process.
  - `analysis`: wall time, tracks a minute, and peak RSS per worker, for the full model at 1,
    4 and default workers, and for the long tracks.
  - `startup`: warm and cold time to first audio.
  - `scale`: start-up time and RSS at 5,000 and 20,000 tracks, from a library cloned from the
    twelve analyses; planner time per choice at 107, 1,000, 5,000 and 20,000.
  - `engine`: block times for 2 decks in bypass, 2 stretching, 2 stretching with four stems,
    and 4 stretching with stems and every effect.
- `--check` compares against the budget table above, held as constants beside the command with
  a doc comment each, and exits non-zero on a miss. A budget whose feature is not built yet is
  reported as "not built", not as a pass.
- `scripts/perf` runs all parts with `--check` and prints one table. CI runs `engine` and
  `playback` and reports without enforcing (shared runners vary), as the frame-budget job
  does.
- Record the first run in `docs/acceptance/m10.md` as the performance baseline. It will miss
  most budgets; that is the starting point.

**Done when.** `scripts/perf` runs end to end on the dev Mac in under 15 minutes, its numbers
agree with section 2.3 of `plan.md` within the spread of two runs, and the baseline is
recorded.

#### PF-02 · Analysis inside a memory budget · L

**Do.**
- **Find where the memory goes** before changing anything: peak by stage for a 4-minute and a
  10-minute track (decode, features, the beat model's input and activations, structure).
  Record it.
- **Make the thread cap real.** The supervisor sets `RAYON_NUM_THREADS`, which the inference
  runtime does not read (it reads `RTEN_NUM_THREADS`, else the count of performance cores;
  confirm in the pinned rten's `threading.rs`). Set the variable it reads. Threads per worker
  = performance cores ÷ workers, at least 1.
- **Bound the model's memory.** Run the beat model in windows with overlap, as its reference
  implementation does for long inputs, joined so the result is the same as today's within the
  M1 acceptance tolerances. If the `beat-this` crate has no way to do this, do the windowing
  in our wrapper.
- **Do not hold what is no longer needed.** Decode in chunks into the feature extractors; drop
  the stereo decode once the mono features exist; keep only what later stages read.
- **Workers by memory, not only by cores.** Workers = min(cores ÷ 2, (physical memory − 3 GB)
  ÷ 0.7 GB), at least 1. On 8 GB that is 4 when nothing plays. While a set plays: 1 (PF-07).
- **Priority follows what is happening.** Workers run at background priority only while a set
  plays. With nothing playing they run at utility priority: the 4× slowdown measured at
  background priority is why a cold start takes minutes.
- Results must not change: same analysis output as before for every fixture (bit-identical
  where windowing is not involved; within tolerance where it is, with the analyzer version
  bumped).

**Done when.** `dj bench analysis --check` passes: ≤ 700 MB per worker including the 15-minute
track, ≥ 8 tracks a minute with nothing playing. The M1 acceptance record is unchanged or its
change is explained. ADR 0037 records the worker rule.

**Touches.** `crates/dj-analysis/src/pipeline.rs`, `decode.rs`, `tracker.rs`;
`crates/dj-cli/src/analyze.rs`; `crates/dj-core/src/config/library.rs`.

#### PF-03 · Start on the first songs; take in the rest as it arrives · L

**Why.** A set waits for the whole folder (ADR 0021): 142 s for 12 tracks, about 21 minutes for
107, hours on a large library. A DJ starts with the record in their hand.

**Do.**
- A set starts when `library.start_after_tracks` (default 8, or every track if the folder has
  fewer) are analysed. Analysis order is fixed (path order), so the first set from a folder
  is the same every time.
- **The pool grows as an input.** Each time tracks finish analysis (or gain stems, ST-04), the
  session receives a "library grew" event carrying their ids, written to the command log like
  any command. The planner sees a new track from the next replan after its event. Replaying
  the log gives the same set: determinism is kept by making arrival an input, not a race.
- **The folder is watched.** Rescan every 30 s while a set plays (no new dependency); a track
  dropped in becomes mixable when its analysis finishes; a track removed leaves the pool at
  the next replan (the playing one is in memory and carries on, as today).
- The status says how many tracks are in the pool and how many are still being analysed; the
  console shows it as one quiet line (SH-08), not a banner.
- Update the session invariants, the randomized command test and `dj soak` for a pool that
  grows and shrinks. Amend ADR 0021 in ADR 0037.

**Done when.** `dj bench startup --check` passes (cold ≤ 30 s). A test starts a set on 8 of 20
tracks, the other 12 arrive during it, and the log replays to the same timeline. A track added
to the folder mid-set is played later in that set. The soak with arrivals is clean.

#### PF-04 · Playback memory, and decoding a window · M

**Do.**
- **Loading without the copies.** Decode and resample in chunks straight into the final
  buffers. Peak while loading one track ≤ 1.3 times its final size (349 MB for a 92 MB buffer
  today).
- **The measurer borrows.** It shares the loaded buffers instead of deep-copying them
  (`crates/dj-cli/src/measure.rs`), and renders only the transition's window plus the margins
  the metrics need, not each song's whole clip.
- **A byte budget for the cache.** `MediaCache` (`crates/dj-cli/src/library.rs`) counts bytes:
  600 MB for mixes, 500 MB for stems (ST-05), both settings. When the tracks the plan needs
  exceed it (very long tracks), the planner's look-ahead drops from two songs to one, and the
  status says so. Audio is never dropped to save memory.
- **Decode a window.** A function that returns `[start, end)` of a track at the engine rate
  without decoding the whole file, sample-identical to the same span of a whole decode, for
  every supported format. MP3 and AAC need care with seeking and priming: decode from early
  enough and trim, and prove equality in a test per format. TX-04 auditions from windows.

**Done when.** `dj bench playback --check` passes the no-stems budget. A test per format shows
window decodes equal whole decodes. Records and measured scorecards of the fixture sets are
unchanged.

#### PF-05 · Real-time scheduling for the render thread · M

**Why.** The render thread is an ordinary thread (`crates/dj-cli/src/play.rs`, where it is
spawned), though the architecture document calls it real-time. On a loaded 8 GB Mac an
ordinary thread can be descheduled for longer than the 200 ms ring holds.

**Do.**
- First, the smallest program that could fail: set a time-constraint policy on a thread and
  join the output device's audio workgroup, on this macOS, from Rust. Record what worked.
- Give the render thread a time-constraint policy sized to its work (period one block,
  computation well under it), and join the device's workgroup where the device offers one.
  The calls live in an `ffi` module with `// SAFETY:` comments (AGENTS.md).
- Set the device buffer size explicitly instead of taking the default; report it and the ring
  fill in the status.
- Count the process's major page faults and expose them as a metric: a page fault under the
  render thread is how memory pressure becomes an underrun. If the count rises during
  `dj bench playback`, lock the engine's own state in memory and pre-touch the buffers of
  clips due in the next 30 s from the loader thread; measure again.
- If setting the policy fails at run time, the thread carries on as today and a counter says
  so. Real-time code returns no errors.

**Done when.** `dj bench engine --check` passes (worst block ≤ 25 % with four decks, stems and
effects, over 30 minutes). The audio end-to-end check passes with the console open. The
allocation tests still pass. ADR 0038.

#### PF-06 · Large libraries · M

**Do.**
- **Do not read every analysis at start.** Keep what selection's first pass needs (tempo,
  key and confidence, body level, energy, duration, flags, tags) in columns or a compact
  summary; load a track's full analysis only when it reaches the shortlist, through a cache
  with a fixed size.
- Read the library once per start, not twice (`crates/dj-cli/src/analyze.rs` and `library.rs`
  both call it).
- Remove the quadratic loop at `crates/dj-cli/src/play.rs:607-611` (an id formatted per
  comparison): compare ids, or index by id.
- A schema change needs a migration that keeps an existing library readable; test it on a
  library written by the current build.

**Done when.** `dj bench scale --check` passes: at 5,000 tracks start-up ≤ 5 s and + ≤ 150 MB;
at 20,000, ≤ 10 s and + ≤ 400 MB; planner time per choice not worse than today. The planner's
choices on the fixture sets are unchanged.

#### PF-07 · One heavy job at a time · M

**Why.** By the end of M10 the live process can want to analyse, separate, transcribe, build
the mashup map, audition and measure, all beside playback. On 8 GB that must be one at a time,
and it must stop when the machine is short of memory.

**Do.**
- One scheduler in the live process for every heavy job. While a set plays: one job at a time,
  at background priority, in this order of right of way: audition (TX-04), measuring, analysis
  of tracks likely to play next, separation (ST-04), the mashup map (TX-07), sung words
  (AN-07), everything else. A job yields at its next chunk boundary when a job with more right
  arrives. Audition alone may run at utility priority, because the plan waits on it.
- With nothing playing, jobs run in parallel up to the worker rule of PF-02.
- **Pause on trouble.** After an underrun: pause every job for 60 s. On the system's memory
  pressure warning (poll `kern.memorystatus_vm_pressure_level` every 2 s): pause everything
  except audition until it clears; at critical, audition falls back to prediction too.
- Every job is resumable: stopping the app mid-separation loses at most one chunk.
- The status lists what is running and what is queued, in words the console can show.

**Done when.** A test drives the scheduler through arrivals, pre-emption, an underrun and a
pressure signal (injected) and checks the order and the pauses. `dj bench playback --check`
passes the "everything the app runs" budget with analysis queued behind a playing set.
ADR 0037.

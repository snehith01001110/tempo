# ADR 0037: Memory and background work on an 8 GB Mac

Status: Accepted (2026-12-03). Amends ADR 0011 (analysis workers), ADR 0015 (the live
process) and ADR 0021 ("a set starts when the folder is analysed", replaced by "a set starts
on the first tracks", PF-03).

## Context

The smallest Mac the software is for has 8 GB (`docs/m10/plan.md` section 1). The M10 budgets
(`docs/m10/1-groundwork-performance.md`) give analysis 700 MB per worker at any track length
up to 15 minutes, 1.5 GB in all while a set plays, and everything the app runs while a set
plays 2.7 GB. At the start of M10 one worker took 1.1 to 1.4 GB for a 4-minute track and
2.5 GB for a 15-minute one (PF-01, PF-02); four workers took 4.9 GB; every worker started a
model thread pool as wide as the performance cores; and workers ran at background priority even
when nothing played, about four times slower.

## Decision

**Analysis holds what it needs, not the file** (PF-02).

- A file is decoded in pieces (`Decoder::decode_pieces`) straight into the loudness meter and
  the mono mixdown: no stereo copy, no whole-file buffer. The spectrograms are walked a frame at
  a time and reduced as they go; the harmonic-percussive split keeps one band's magnitudes and
  works a frame at a time; the attack envelopes filter and sum a sample at a time and compute
  the look-ahead maximum only where an attack is sought.
- Every stage that reads the signal runs before the beat model, which takes the signal and
  drops it before the model runs. The model's working memory (about 505 MB for the full Beat
  This! model, whatever the track's length, at any thread count) is therefore never added to the
  signal's. The `beat-this` crate already runs the model in 30 s windows with borders
  (`CHUNK_SIZE` 1500 frames), so its memory is bounded; it is not windowed again.
- Results are bit-identical to the whole-file pipeline on every fixture, with the full model and
  with the DSP tracker, and on the performance set's MP3, AAC and FLAC files; the analyzer
  version is not bumped. Tests hold the streaming paths to the whole-file ones.
- Workers run with the allocator in its space-efficient mode (`MallocSpaceEfficient=1`, read by
  Apple's libmalloc at process start). By default the allocator keeps freed memory for reuse,
  and a worker's resident size grows to the sum of its stages' peaks (about 890 MB for a
  15-minute track) and carries into the next track. In space-efficient mode it is the largest
  stage's (692 MB), at the same speed. The variable is not in the `malloc` manual; a system that
  ignores it behaves as before. A worker still holding more than half its budget between tracks
  leaves, and the supervisor starts a fresh one (not counted as a crash).

**Workers by memory, not only by cores.** With `library.analysis_workers = 0`: workers =
min(cores ÷ 2, (physical memory − 3 GB) ÷ 0.7 GB), at least 1 (`LibraryConfig::workers_for`).
8 GB with 8 cores: 4. While a set plays: 1.

**Threads per worker** = performance cores ÷ workers, at least 1, through `RTEN_NUM_THREADS`,
the variable the model runtime reads (rten 0.24, `threading.rs`; `RAYON_NUM_THREADS`, set
before, is read by nothing the workers run).

**Priority follows what is happening.** While a set plays, workers run at background priority
(throttled; they can never compete with audio). With nothing playing they run under the utility
QoS clamp. A thread's own QoS is not inherited by threads it starts (measured: children of a
utility thread run at default), and the model's pool starts its own threads, so the clamp is
set for the whole process: the worker re-executes itself through `posix_spawn` with
`POSIX_SPAWN_SETEXEC` and `posix_spawnattr_set_qos_class_np(QOS_CLASS_UTILITY)` (same pid,
arguments and environment; measured: every thread at priority 20, against 31 by default and 4
in background). If that fails the worker runs at default priority.

**One heavy job at a time while a set plays** (PF-07). Every heavy job of the live process
registers with one scheduler (`crates/dj-cli/src/jobs.rs`) and asks at each chunk boundary
whether it may go on. Right of way: audition, measuring, analysis, separation, the mashup map,
sung words. While a set plays one job runs; with nothing playing, as many as the worker rule
allows. After an underrun every job waits 60 s. The system's memory pressure
(`kern.memorystatus_vm_pressure_level`, read every 2 s): at warning everything but audition
waits; at critical audition waits too and the planner uses prediction alone. The decision is
one pure function of the jobs and the conditions, tested without threads.

- A chunk is a transition for measuring and a track for analysis. Analysis runs in worker
  processes, so "waiting" stops them (SIGSTOP) and continues them (SIGCONT); a stopped worker
  keeps its memory but takes no CPU. A job stopped with the app loses at most its chunk: an
  unfinished track is analysed again at the next start (ADR 0011's orphan recovery).
- The status's `library.work` lists each job and where it stands, in words.

**A set starts on the first tracks; the rest join it** (PF-03).

- A set starts when `library.start_after_tracks` (2; 8 until the opening below) of a newly
  chosen folder are analysed. The
  tracks it starts with are fixed by the library, not by timing: those whose analysis was
  current when the folder was chosen, and the first of the rest in path order. Jobs are queued
  and claimed in path order, so a folder's first set is the same every time. With fewer tracks
  than that, every track; a resumed set also waits for the track it resumes, a `--first` track
  for itself.
- **Arrival is an input.** A watcher thread (`crates/dj-cli/src/pool.rs`) reads the library
  (never the analysis threads) every 2 s and hands the control loop the tracks whose analysis
  finished and those whose files left the folder. The session takes them as a pool change
  (`Session::library_changed`): it rebuilds the planner from every track the set has known,
  excludes those that left, drops requests for them and replans what is not committed. The
  change is logged in `commands.jsonl` like a command (caller and kind `library`); the first
  entry names the starting pool. Replaying the log with the same tracks gives the same set
  (`crates/dj-server/tests/pool.rs`). Timing decides when a track arrives; the log makes that a
  recorded input, as a host's command is.
- **The folder is watched.** While a set plays, the folder is scanned again every
  `library.rescan_interval_s` (30 s) by running analysis again when none runs (no new
  dependency; an unchanged folder costs a directory walk). A file added joins when analysed; a
  file removed leaves the pool at the next replan; the playing track plays on from memory.
- **The opening** (amended 2026-12-03, PF-03's cold start). Time to the eighth track is set by
  throughput, whatever the workers' shape: eight four-minute tracks took 105, 106, 110 and
  133 s with 8 workers × 1 model thread, 2 × 6, 4 × 3 and 2 × 3 (load 24 to 55), so a set
  that waits for eight cannot start in 30 s. What a shape changes is which tracks finish
  first: two workers with every core between them finished their two tracks in 19 to 30 s.
  So a set starts on two tracks (the opener is chosen from two), and until
  `library.opening_tracks` (8) of the folder are analysed, analysis runs the opening:
  `start_after_tracks` workers, at most two (1.4 GB at most, inside the 1.5 GB analysis may
  use beside a set, PF-02), each with model threads = cores ÷ workers (every core, not only
  the fastest tier), at utility priority whether or not the set has started. The set's
  first transition is committed only half a second before it starts (the session's lead),
  minutes into the opener, and the opening's tracks join the pool meanwhile (logged as
  arrivals, as any track that joins). Measured at load average 50 with other work on the
  machine: first audio at 40 s, 7 of the 8 in the pool when the first transition was chosen
  (197 s), the eighth 7 s later, 0 underruns. While the set plays, PF-07's measuring job takes its turn before each transition and
  the opening's workers wait for it. Audio
  stays first: the render thread runs under its real-time policy (ADR 0038), and an
  underrun stops every analysis worker for 60 s (PF-07). After the opening the rule below
  holds.
- **Workers follow the set.** When the set plays and the opening is over, every worker drops to
  background priority at once (`setpriority` on the child) and all but one are asked to leave
  after the track they are on (a `retired_workers` row in the library's `meta` table, read by
  the worker between tracks); new workers start at background priority. Choosing another
  folder stops the run at once: its workers are killed and their tracks queued again without
  counting an attempt. A worker whose parent process is gone (the live process killed or
  crashed) leaves before its next track rather than analyse the rest of the queue alone.
- **A track may not repeat within half the pool it was chosen from.** The history window and
  the session's invariant use the pool's size at the time of each choice (it grows and
  shrinks), not every track the planner holds. When no track not yet played fits (a small pool
  still growing, or the unplayed ones too short), a track played more than half a pool ago
  may come back rather than the set running dry (found by the soak with arrivals).
- **The status says what is happening.** While waiting: `starts_after` (tracks still needed)
  and `starts_in_s` (rounds of workers times seconds a worker takes for a track: measured in
  this run once a track is done, else what this machine measured last, kept in the library's
  `meta` table, else 90 s). While playing: `pool` and `pending`.

**One analysis per library** (GW-06). Analysis takes an advisory lock on a file beside the
database (`<db>.analysis.lock`, holding the process id) for as long as it runs; the system
releases it if the process dies. A second `dj analyze`, `render --auto` or `audit` on the same
library stops with a message naming the holder instead of queueing the first one's jobs
again; the live process waits for it (and stops waiting when its folder is changed).

**Playback holds each song once** (PF-04).
- **A track loads in pieces.** The decoder hands pieces to the converter to the engine rate,
  which writes them straight into the track's final buffers, sized from the container's
  recorded length plus 1 % (that length is a hint; the decoded stream decides). The pieces
  joined are sample for sample the whole decode converted as before (a test). Peak while
  loading is 1.01 to 1.22 times the loaded track (it was about 3.8).
- **Buffers are copied when they grow, never `realloc`ed.** macOS moves a large allocation
  grown in place by remapping it copy-on-write; its pages are then faulted in on first read,
  which is the render thread. The first build of this loader ran 115 underruns in the
  playback bench and its resident size read 86 MB with 300 MB held for that reason.
- **A dropped song's memory is not given back at once, for now.** macOS keeps freed large
  blocks resident for reuse (and does not reuse one for a smaller song), so after a
  transition the process holds about a song more than it uses: 318 MB with three songs held,
  417 MB after a transition with the same three. Restarting `dj play` and `dj serve` with
  `MallocLargeCache=0` brought steady memory to 326 MB, but the debug build's measurer of
  played transitions then missed its 90 s deadline (`live_cli`, twice; it passes with the
  cache on), so it is not done. Next: hand freed song buffers back explicitly (their own
  mapping, or `madvise` before they are freed) instead of changing the allocator.
- **Buffers are shared, not copied.** The engine's media, the offline renderer and the
  measurer of played transitions hold `Arc<TrackBuffer>`; the measurer borrows the player's.
  Its renders of each song alone stay whole clips: the audit's body level is a percentile of
  the whole clip, so a window would change measured scorecards.
- **A byte budget, and the look-ahead pays for it.** `engine.memory.mixes_mb` (600) and
  `stems_mb` (500, used by ST-05). When the playing song and the songs planned ahead would
  not fit, the set plans one song past the one coming in instead of two, and
  `metrics.plan_ahead` says 1. Audio is never dropped to stay inside the budget: the songs
  that play are always loaded.
- **A window decodes without the rest of the file.** `TrackBuffer::load_window` returns
  `[start, end)` at the engine rate: symphonia seeks to 16 384 frames before `start` and
  discards up to it (MP3 frames carry state); the system decoder (AAC, ALAC; ADR 0039)
  decodes from the start and discards, since its seeking was not proved identical; the
  converter restarts one chunk early (its only state is the last chunk's overlap). A test
  per format (WAV, AIFF, FLAC, MP3 with and without the gapless tag, AAC-LC, HE-AAC, ALAC)
  shows windows equal the whole load bit for bit.

## Consequences

- A cold start no longer pays background priority's slowdown when nothing plays, and no longer
  waits for the whole folder.
- Each pool change rebuilds the planner (its memo is lost). At thousands of tracks arriving
  this is the control loop's cost to watch (`dj bench scale` measures start-up, not arrivals).
- `dj play` (the terminal command), `dj soak` without `--arrivals`, `render`, `audit` and the
  feedback tools still analyse the whole folder first.
- The beat model is now the largest thing a worker holds. Getting under 700 MB with room to
  spare needs a smaller model input window, which changes beats; that is a separate decision
  with the analyzer version bumped.
- `MallocSpaceEfficient` is Apple's and undocumented in the manual page; if a macOS release
  drops it, `dj bench analysis --check` shows it (the per-worker budget fails), and the
  recycling of workers bounds the damage to one track.

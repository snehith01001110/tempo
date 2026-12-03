# ADR 0037: Memory and background work on an 8 GB Mac

Status: Accepted (2026-12-03). Amends ADR 0011 (analysis workers) and ADR 0015 (the live
process). ADR 0021's "a set starts when the folder is analysed" is amended by PF-03, which
extends this record.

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

## Consequences

- A cold start no longer pays background priority's slowdown when nothing plays.
- The beat model is now the largest thing a worker holds. Getting under 700 MB with room to
  spare needs a smaller model input window, which changes beats; that is a separate decision
  with the analyzer version bumped.
- `MallocSpaceEfficient` is Apple's and undocumented in the manual page; if a macOS release
  drops it, `dj bench analysis --check` shows it (the per-worker budget fails), and the
  recycling of workers bounds the damage to one track.

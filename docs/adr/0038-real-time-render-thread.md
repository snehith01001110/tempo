# ADR 0038: Real-time scheduling for the render thread

Status: Accepted (2026-12-03). Amends ADR 0015 (the live process).

## Context

The render thread fills a 200 ms ring that the device callback drains (ADR 0015). Until M10 it
was an ordinary thread, though `docs/architecture.md` calls it real-time: on a loaded Mac
(the development Mac ran at load average 15 to 85 while lanes built and measured) an ordinary
thread can wait longer than the ring holds. PF-01 measured its worst block at 54 % of the
block's budget (load about 45) and PF-07's run 76 % (load about 30 to 50), with no underrun.
The device's buffer was whatever CoreAudio chose, and nothing counted page faults, the way
memory pressure turns into an underrun.

## Decision

**First the smallest program.** On macOS 27 (Apple silicon), from Rust, without privileges:
`thread_policy_set(THREAD_TIME_CONSTRAINT_POLICY)` on an ordinary thread returns
`KERN_SUCCESS` and `thread_policy_get` reads the values back (timebase 125/3: 24 MHz ticks);
the default output device's `kAudioDevicePropertyIOThreadOSWorkgroup` hands over an
`os_workgroup_t` that a thread of ours can join (`os_workgroup_join` returns 0) and leave.
The device reported a buffer of 512 frames and a range of 15 to 4,096.

**The render thread runs under a time-constraint policy**: period one block (128 frames at
48 kHz, 2.67 ms), computation half a block, constraint one block, preemptible. It is set by the
thread itself before its first block, through `crates/dj-cli/src/ffi/realtime.rs`. When the
kernel refuses, the thread carries on as an ordinary thread and the status's
`metrics.realtime_refused` counts it; real-time code returns no errors.

**It joins the output device's audio workgroup** when the device offers one (not with the
silent virtual device), so the system schedules it with the device's I/O thread. Membership
is left on the same thread when the set stops (the type is neither `Send` nor `Sync`).
`metrics.in_audio_workgroup` says whether it joined.

**The device buffer is set, not taken**: `engine.output.device_buffer_frames` (default 512,
what the default device chose anyway), clamped to the device's range; if the device refuses,
the default is taken and the status says so. The status reports the buffer
(`metrics.device_buffer_frames`, `null` when unknown) beside the ring's fill.

**Major page faults are counted** (`proc_pid_rusage`, `ri_pageins`) and published as
`metrics.page_ins`, sampled on the control thread; `dj bench playback` records their rise
over the run.

## Consequences

- A time-constraint thread that overruns its computation for long is demoted by the kernel
  to an ordinary thread. With two decks a block takes p99 128 µs of its 2,666 (PF-01); with
  four stretched decks with stems and effects, p99 942 µs and at worst 1,701 µs over 30
  minutes (`dj bench engine`, PF-05). The scheduling keeps the tail close to the p99 (an
  ordinary thread, unpaced, at load 55: 25 to 39 ms at worst); what is left is the stretcher,
  whose work on four decks lands in the same blocks (with every deck at rate 1, p99 520 µs).
  Spreading it is engine work, recorded under PF-05's "Not met".
- Locking the engine's memory and pre-touching the next 30 s of clips is done only if the page
  faults rise during `dj bench playback` (PF-05's rule); see the PF-05 record.

## Amendment (M10, 2026-12-03): the stretcher's work spread; what the block budget measures

Also amends ADR 0046 (the stagger) and ADR 0001 (the stretcher's crate).

**What the slow blocks contained.** `dj bench engine` now records, for every block over a
quarter, each deck's time, its stretcher's `process` and its engagement (reset, seek, run-in).
On the build before this amendment (2 minutes, load 35 → 24): 1,936 of 45,000 blocks over a
quarter, p99 1,105 µs, worst 2,501 µs. Every block over a quarter was the stretchers' periodic
step (about 250 µs a deck at that load, 87 % of the block's time). In the bench's first round
all four decks stepped in the same block: ADR 0046's stagger starts a stretcher up to one
interval before it is needed, which it cannot do before sample 0. The two worst were clip
starts: four decks resetting, seeking and stepping in one block (1,789 µs), and the very first
block (2,501 µs: the render code run for the first time).

**The stretcher's computation is split.** Signalsmith Stretch can spread each step's analysis,
phase prediction and synthesis over the interval before the step is due (`splitComputation`,
documented upstream: "introduces one extra interval of output latency, and uses this to spread
the computation out more evenly"). The Rust wrapper we used (`signalsmith-stretch` 0.1.3) does
not expose it, so the same library headers it shipped (Signalsmith Stretch and the FFT and
STFT headers of Signalsmith Linear, MIT, unmodified) are vendored in `crates/dj-dsp/vendor/`
with a C interface of our own (`cpp/stretch.cpp`, `src/ffi.rs`), compiled by `cc` at `-O3` in
every profile. The crate, and with it `bindgen` and libclang at build time, is gone; the
notices name the vendored code inside `dj-dsp`. The split stretcher's output is the unsplit
one's one interval (1,440 frames, 30 ms) later, within 4e-6 of a 0.6 peak (a dj-dsp test);
the deck compensates the latency as before and fades the stretcher in 30 ms later after an
engagement (the bypass path carries the deck until then, as before). Its steps no longer land
in one block, so `step_interval` is 0 and ADR 0046's stagger is idle for it (kept for a
stretcher that steps).

**One deck engages its stretcher per block.** Decks whose clips start in the same block
engage one after another, a block apart; a deck waiting plays its bypass path, as every deck
does until its stretcher is warm (three blocks, 8 ms, at most with four decks). The deck no
longer resets the stretcher at a clip's start as well as at its engagement.

**What the budget measures.** The live renderer fills a ring of `engine.lookahead_ms` (200 ms,
9,600 frames) ahead of the device (ADR 0015): one slow block costs the ring its time, and
audio stops only if the ring drains. `dj bench engine` now also plays its four decks through
the live renderer and ring, drained by the silent device in 512-frame callbacks in real time,
and reports the fewest frames the ring held at a callback: 9,600 of 9,600 over 3 minutes with
the split stretcher (load 28 → 25), 9,088 with it unsplit (load 37 → 14), 0 underruns either
way; a new verdict requires 0 underruns. The worst-block budget (≤ 25 %) is kept as it was:
it is the margin for a Mac half as fast and for this policy's computation (half a block),
which a thread that overruns for long loses. One change to its protocol: the bench renders the
first ring untimed, as the live process does before the device starts (`Renderer::pump` before
`start`), because those blocks have no deadline; every block after them counts.

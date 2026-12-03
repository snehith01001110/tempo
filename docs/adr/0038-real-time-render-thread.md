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

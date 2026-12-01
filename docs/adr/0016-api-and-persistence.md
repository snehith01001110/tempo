# ADR 0016: API, metrics and session persistence

Status: Accepted (2026-12-01)

## Context

M5 asks for:
- an `axum` HTTP and WebSocket API;
- a command log with idempotency keys and caller identity;
- session persistence and crash recovery;
- a metrics endpoint (xruns, ring fill, render-time p99, limiter gain reduction).

The API must never disturb audio, and a restart must not lose the set.

## Decision

**API off the audio path.** The server runs on its own thread with a single-threaded tokio
runtime. It reaches the control loop through a bounded queue of commands, each carrying a
one-shot reply. The loop polls that queue without blocking every 20 ms tick. Status goes the
other way through a watch channel. The render thread and device callback never see the API.
A command the loop does not answer within 2 s gets `503`.

**Commands name tracks by id or file name.** Only the control loop knows the library, so it
resolves names (exact, then unambiguous prefix). The API stays a thin transport.

**Command log.** Every command, with caller, request id, idempotency key and acknowledgement,
is appended to `commands.jsonl` as soon as it is handled. Idempotency keys are honoured in
memory for the life of the process.

**Metrics without allocation.**
- Block render times go into a fixed log2 histogram of atomics; p99 is reported as an upper
  bucket edge.
- The ring's low-water mark, seen from the device side, and the deepest limiter reduction are
  published once per second of output.

**Persistence.**
- A snapshot is written atomically (temporary file, then rename) every second and on exit.
  It holds the sounding track and its position, the tracks played before it, the forced queue
  and `play_soon` deadlines, relative to the current track.
- Resume starts a new session with that track at its position under a 2 s equal-power
  fade-in, keeping history (no repeats), queue and deadlines.
- Output time restarts at zero in the new process. Only musical state carries over, never
  sample positions.

**Clean start.** The first timeline of a session starts at once rather than 0.5 s ahead.

## Consequences

- Idempotency does not survive a restart: a client retrying across a crash may apply a
  command twice. The command log has what is needed to fix that (backlog).
- At most one second of set position is lost on a crash. The resumed track starts within that
  second of where it was, faded in.
- The API has no authentication; it binds to localhost by default. (ADR 0019 adds Host and
  Origin checks so a web page cannot use it.) Guest access (later) needs
  auth and rate limits in front of it.
- The library is read at start-up only: tracks dropped in mid-event are not picked up yet
  (backlog). (ADR 0021: a client can now choose another folder at run time.)

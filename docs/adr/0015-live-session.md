# ADR 0015: The live session and its threads

Status: Accepted (2026-12-01)

## Context

M4 plays a set live and must keep audio uninterrupted while the operator changes the plan at
any moment. The brief fixes the thread model (render thread into a ring, a device callback
that only copies, control thread, janitor, loaders) and the command semantics. It leaves open
how replanning stays consistent with audio already rendered, how conflicting requests
resolve, and what happens when a long set has played every track.

## Decision

**Commit point.** The session is driven by the renderer's position (`now`), never a wall
clock. Transitions that start before `now + 0.5 s` are committed; everything after is
replanned on every event and the whole set is recompiled from scratch, so committed audio
compiles identically every time. New timelines start at `now + 0.5 s`, beyond the 200 ms
render look-ahead plus control-loop latency.

**Deck continuity.** A deck keeps its state across revisions only for the same clip, meaning
the same track starting at the same output sample. The same track played again later starts
afresh.

**Requests.**
- `play_next` and `play_soon` feed a forced queue. Entries leave the queue only when their
  transition is committed, so later replans cannot forget them.
- `play_soon` deadlines are recorded as positions in the play order and checked as a session
  invariant.
- Conflicts go to the earlier commitment. A `play_next` that would push an earlier
  `play_soon` past its deadline is queued right after it. A `play_soon` that cannot meet its
  deadline without breaking an earlier one is refused. Either way the acknowledgement says why.

**Skip.**
- If a transition is running, the remainder is compressed into 4–8 beats. The outgoing track
  fades from its current gain; the incoming track's fader, low band and filters return to
  neutral. Tempo is untouched, so beats stay aligned.
- Otherwise the next track is the forced or planned one, which is already loaded. It is mixed
  in by an express template whose whole transition, ramp included, lies within
  `skip_max_wait_beats` of the commit point. Phrase starts are preferred, then downbeats.
  Never a cut.

**Long sets.** After every track has played, the older half of the library may play again,
so a 12-hour session never runs out.

**Dead air.** If the output stays below `dead_air_threshold_dbfs` for `dead_air_max_s`
outside a transition, the session skips. Every time it fires it is counted as an error.

**Threads.** The brief forbids system calls on the render thread. It sleeps 1 ms when the
ring is full, between blocks and never while holding data. The ring (200 ms) covers far more
than that. The device callback reaches its frame source through `try_lock`, which never
waits. The lock is only contended while a lost device is being reopened, and then the
callback plays silence. Loading happens on the control thread, minutes ahead of need: the
renderer keeps playing from its timeline meanwhile, so only command latency is affected.

## Consequences

- Randomized command tests and `dj soak` check every invariant after every command and
  require zero xruns, stretcher resyncs, plan errors and dead air.
- Requests never silently disappear, but a conflicting request can be refused.
- Session persistence and crash recovery are specified for M5; a restart today begins a new
  set.

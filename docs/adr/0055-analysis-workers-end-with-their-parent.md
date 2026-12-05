# ADR 0055: Analysis workers end with the process that started them

Status: Accepted (2026-12-05). M10, a bug found while the lanes ran (not a ticket). Amends ADR
0011 (analysis workers), ADR 0037 (workers stopped by the scheduler) and ADR 0040 (the engine
and its workers in one process group).

## Context

75 `dj analyze-worker` processes were found running with parent PID 1, several hours old,
left by `dj serve`, `play`, `audit` and `analyze` runs that had been killed. Some were
stopped. SIGTERM did not end them; SIGKILL did. In the app this would leave workers after a
crash or a force-quit.

Three causes:

- A worker checked for its parent only between tracks (`parent_id()` before each claim), so
  a killed parent left it analysing to the end of its track, minutes with the beat model.
- A worker the scheduler had stopped (SIGSTOP, ADR 0037) when its parent died stayed stopped
  for good: nothing would continue it, and a stopped process holds SIGTERM pending. The
  system wakes a stopped process whose process group loses its parent (SIGHUP, then
  SIGCONT), but workers were in their parent's group, which a terminal's job, a script or a
  test runner keeps alive.
- Once the app had gone, the engine ignored SIGTERM (to finish saving the set) and SIGTERMed
  its own group; a worker started after that inherited the "ignore" disposition and ignored
  every SIGTERM sent to it later.

## Decision

**A worker leaves on its own as soon as its parent is gone, mid-track.** The parent starts
each worker with `--parent <its pid>` and a pipe on the worker's standard input whose other
end only it holds (close-on-exec, so no other child inherits it). A thread of the worker
reads the pipe to its end; another checks, every 100 ms, the end of the pipe, the parent's
pid against `--parent`, and whether SIGTERM or SIGHUP arrived. When any says so, it puts the
track the worker is on back in the queue without counting an attempt
(`Library::release_job`, on a connection of its own, only if that worker still runs that
track), then ends the process at once with `_exit(0)` (no exit handlers run under the
analysis). The worker claims a track under the lock the watch takes before it ends, so the
watch always knows the track. The pipe closes whenever the parent goes, even under SIGKILL,
and whenever the parent drops the worker; the pid check is the second line.

**Each worker in a process group of its own.** If a worker is stopped when its parent dies,
its group is left without a parent in the session and the system sends it SIGHUP and SIGCONT
(checked on this macOS: a stopped child of a killed parent in its own group is gone at once),
and the worker leaves as above. Ctrl-C in a terminal reaches only the parent; the workers
follow it through the pipe.

**SIGTERM and SIGHUP are caught by the worker** (`sigaction`, a handler that only stores an
atomic), which also replaces an "ignore" inherited from whoever started it. A worker sent
SIGTERM puts its track back and exits with success; a running parent replaces it without
counting a crash.

**The parent ends its workers when it ends.** The workers of a run are held in a pool: when
the run stops (another folder, the end of the queue, an error, a return), every worker still
running is sent SIGCONT and SIGTERM, given 2 s, then killed and waited for, and jobs still
marked running are put back. `dj serve` ends its workers at shutdown (`end_workers`: no new
worker starts, each one is asked to end, the engine waits up to 3 s); when the app's pipe
closes it asks them at once. A worker is signalled only while registered and unregistered in
the same lock as it is waited for, so a pid signalled never names another process.

The app (ADR 0040) still starts the engine in a group of its own and ends that group by force
after its grace; the workers are no longer in it and leave through their pipes when the
engine goes.

## Consequences

- No worker outlives its parent by more than about 0.1 s while it can run, stopped or not
  (the test kills a parent with SIGKILL mid-analysis, one of its three workers stopped, and
  requires every worker gone within 5 s, the tracks back in the queue with no attempt
  counted).
- A killed run no longer spends an attempt of the tracks its workers were on.
- Nothing here touches the real-time path: the watch, the pool and the registry run on the
  worker's own threads and the analysis supervisor's thread.
- A worker's own descendants (none today) would not be ended with it.

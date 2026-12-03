# ADR 0021: Music is chosen at run time, from the console

Status: Accepted (2026-12-01). Amends ADR 0016 ("the library is read at start-up only"). Amended
by ADR 0037: a set starts on the folder's first tracks, and the rest join it (PF-03).

## Context

`dj serve <dir>` read and analysed one folder before it answered anything, and the folder
could only change by restarting it. For an operator that means a terminal, a path typed by
hand, and a dead page for as long as analysis takes. The console should open at once, and the
music should be chosen in it, like any application.

## Decision

- **`dj serve` starts without music.** The API answers immediately. With no folder argument it
  plays nothing until the operator chooses a folder, every time (owner's decision,
  2026-12-02); `--resume` alone goes back to the folder of the saved set (`folder.txt` in the
  state directory).
- **A supervisor runs the sets.** At most one set plays and at most one folder is analysed at
  a time. Analysis runs on its own thread (and its worker processes), never on the control
  loop. When it finishes, the old set stops (saving its session) and the new one starts; until
  then the old set keeps playing.
- **Choosing a folder.** `POST /v1/library/folder` takes a path on the engine's machine.
  `POST /v1/library/pick` opens the native macOS folder picker on the engine's Mac and waits,
  on the API's blocking pool, for as long as the person needs. A browser cannot give a page a
  real folder path, and the engine and the console run on the same Mac, so the engine shows
  the picker. One picker at a time.
- **Stop and play.** `POST /v1/stop` stops the music and keeps the engine running;
  `POST /v1/play` plays the current folder again, resumed or from the start. Closing the
  browser does not stop the music, by design (a crashed page must not end a set), so the
  console has a Stop button that does.
- **Status.** `library` (`empty`, `analysing` with tracks pending, `ready`, `failed`,
  `stopped`) is published with every status; `session_id` changes with every new set.
- **One spelling of a folder.** Folders are canonicalized before scanning and lookup, so
  `/var/…` and `/private/var/…`, or a symlink, name the same tracks.

## Consequences

- The deferred item "start the API before analysis" from the UI plan is done.
- Switching folders leaves a short gap while the old set stops and the new one starts. A
  crossfade between sets would need both libraries in one engine.
- Anyone who can reach the API can point the engine at any folder on its machine, or open a
  dialog on its screen. The Host and Origin checks (ADR 0019) keep web pages out; the API still
  listens on loopback only until it has authentication.

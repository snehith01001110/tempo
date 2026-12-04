# ADR 0027: Transition records and feedback

Status: Accepted (2026-12-02). Plan: `docs/host/plan.md`, section 3, FB-01 to FB-08. Amended by
ADR 0025 (EN-02): a record holds all of its transition's clips, with their roles.

## Context

The owner rates transitions by ear in the console. A rating is only useful if it is tied to
exactly what the DJ did, and to the build that did it, so that a change can be measured
against it. Before this, a transition was only "the one from A to B".

## Decision

- **Ids.** Every transition has the id `"<session_id>:<n>"`, `n` counting the set's
  transitions in play order from 1. A resumed set continues the count of the set it resumes.
  A planned transition keeps its id while its content may change, so each also carries a
  `recipe`: a 64-bit FNV-1a hash (16 hex digits) of its `TransitionSpec` as JSON.
  `(id, recipe)` names exactly what was shown or rated.
- **Records.** When a transition starts sounding (its start is at or before the rendered
  position), the control loop appends one JSON line to `transitions.jsonl` in the state
  directory: the two tracks (names, tags, BPM, key and its confidence), the whole
  `TransitionSpec` and its placed times, the exit and entry mix points, the cost, the
  prediction, the cause (`planned`, `skip`, `sooner`, `request`, `nudge`, `dead_air`), the
  situation the planner saw (so the choice can be made again), the build (commit,
  `PLANNER_VERSION`, analysis provenance, a digest of the planner settings) and the two clips
  of the compiled timeline (so it can be rendered again exactly).
- **Build stamp.** `dj-cli`'s `build.rs` embeds the git commit (`-dirty` with local changes).
  `dj_planner::PLANNER_VERSION` is bumped whenever planning, templates, prediction or
  compilation change what is played for the same inputs. `dj --version` prints both.
- **Ratings** (`POST /v1/feedback`) are thumbs up or down with optional reasons from a fixed
  list (`dj_core::feedback`), each reason belonging to one verdict. Only the running
  transition and the latest `feedback.rateable` finished ones can be rated, until
  `feedback.window_s` after each ends: rating is live (owner's decision D1). The latest rating
  of a transition counts; every one is kept in `feedback.jsonl`. Guest ratings are refused
  until a guest page exists, and will go to their own file.
- **Signals** nobody has to tap (skips, sooner, requests, stops, other music, and later
  steering) go to `signals.jsonl` with the track heard, where in it, and the transition last
  finished. A skip within 30 s of a transition's end is flagged: it may be about the
  transition or the song. Signals are weaker than ratings and reported apart.
- **Audio first.** Writing a record never stops a set: a failed write is logged and counted.
- **Privacy.** The records name the owner's music. They stay in the state directory; only
  aggregate numbers are ever committed.

## Consequences

- Statuses carry `id`, `recipe`, `pivot_s` and `end_s` on every transition, and
  `last_transition` (the latest finished one, until the next starts), so a console can rate
  it and every open console agrees on what is being rated.
- A record is written when the rendered position passes the start, up to 0.2 s before it is
  heard. That is close enough for a record of what was planned; it says nothing about what
  was heard.
- Records written before a field existed lack it; readers use defaults.
- EN-02 (ADR 0025): `timeline` holds the transition's clips, outgoing, incoming, then any it
  added (a tease, an acapella, a loop), and `roles` names each; `roles` is written only when
  there are more than the two, so an ordinary record is unchanged and older ones still load.

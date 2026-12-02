# ADR 0029: Steering the DJ's choices

Status: Accepted (2026-12-02). Amends ADR 0015. Plan: `docs/host/plan.md`, D9, HU-04, HU-06.

## Context

The owner wants to nudge the DJ: see its shortlist with reasons, take another candidate,
veto its pick, ask for another technique. The DJ keeps the timing and the mixing (D9), and
every override is also feedback.

## Decision

- **The trace.** Every step carries its cost by part (`dj_planner::CostParts`), summing to
  its cost, and the session keeps the shortlist the DJ compared for each step it chose itself
  (`planner.sequencing.shortlist`, 6). Costs are added in the same order as before; nothing
  planned changes.
- **`take {track}`**: the song comes next, planned as `play_next` (deadlines of earlier
  `play_soon` requests still hold). Its transition's cause is `nudge`; the signal log keeps
  the DJ's own pick and where the taken song ranked.
- **`veto {track?}`** (default: the planned next song): the DJ leaves it out of its own
  choices for `planner.requests.veto_songs` (8) songs (`Planner::set_avoided`). A request for
  it still plays it. Refused once its transition has started ("use Skip"). A pending skip
  into it is re-planned into another song within the same window.
- **`technique {template}`**: the next transition uses that technique, if the pair allows
  it (`Planner::techniques`), through replans, until it starts or the next song changes.
  Otherwise refused with the techniques the pair allows. Never silently replaced.
- **The DJ keeps the timing.** Each answer says when, in the song's bars ("next: echo_out in
  72 s, at bar 81"). ADR 0015's rules hold: never dead air, a late command moves the mix to
  the next good moment.
- **Determinism and persistence.** Vetoes, the forced technique and taken songs are planner
  inputs kept in the session and in `session.json`; `--resume` keeps them.

## Consequences

- A veto narrows the pool; with a small library the DJ may have to use songs it ranked low.
- The soak presses the three commands at random with the others (12 h, no underruns).

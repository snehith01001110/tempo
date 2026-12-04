# ADR 0046: Headroom for three and four decks; the stretchers' steps staggered across decks

Status: Accepted (2026-12-03). Extends ADR 0013 (the stretch path), ADR 0022 (the transition
audit) and ADR 0038 (the render thread's budget).

## Context

M10 brings passages where three or four decks sound at once (a tease, a double drop) and the
engine defaults to four decks (EN-04). Two things had not been measured with four:

- **The master limiter.** It catches peaks; it is not meant to hold a whole mix down. Four
  decks each at the target loudness add up to about 6 dB more than one, and nothing in the
  compiled timeline made room for that.
- **The render block.** PF-05 measured `dj bench engine` (four decks, stems, every effect):
  64 % of the block at worst, p99 35 %. Every deck's time-stretcher does its heavy work (an
  analysis and synthesis step) once every 30 ms of output, counted from the moment it was
  started. Decks started together step in the same block, every 11.25 blocks.

## Decision

**The audit measures how long the limiter holds the mix down.** The offline renderer hands
the limiter's smallest gain in each block to a callback (`render_range_metered`); the audit
reports `limiter_hold_s`, the longest run of blocks with more than 3 dB of gain reduction
(`LIMITER_HOLD_DB`), and one second is the most it should be (`LIMITER_HOLD_MAX_S`).

**The planner stages the master gain at compile time** (`dj_planner::lanes::stage_gain`,
`planner.staging`). Every 100 ms of a span where at least three clips overlap, it sums the
sounding clips' predicted levels by power (each song's short-term loudness from analysis,
plus its trim and its fader), and brings the master gain down by what the sum exceeds the
loudest of them by, beyond 3 dB (two equal decks add 3 dB, which a two-deck blend already
plays at). The gain is down 0.5 s before it is needed (the predicted levels are 3 s
averages) and comes back at 6 dB per second. Where at most two clips overlap nothing is
written, so sets of two-deck transitions compile exactly as before; a timeline that already
has a master gain lane is left alone (a template that writes one owns it).

**Each deck's stretcher steps at its own phase.** `TimeStretcher::step_interval` says how
often a stretcher does its heavy step (1,440 output frames at 48 kHz for the default
preset). Deck `i` of `n` is staggered by `interval × i / n` output frames: when it engages
at output sample `t0`, it starts the stretcher up to one interval earlier, so its steps fall
at that phase of the interval, and discards what it produced before `t0`. The cost is one
extra step and under an interval of input in the engaging block.

**The planner can write every lane the engine has** (`dj_planner::lanes`): mid and high EQ,
filter resonance, an echo on any deck (the incoming one too), a pitch that moves, the master
gain. Templates do not use them yet (TX-02 and later decide when).

## Consequences

- Stretched audio differs from before in its last bits (the stretcher starts a little
  earlier and from a different phase); renders stay deterministic.
- On the fixtures, four decks at the default −14 LUFS never hold the limiter over 3 dB at
  all (the deepest reduction is 2 dB): their peaks are short, and the limiter lets go
  between them. Staging takes 1.3 dB off the deepest reduction (at −14 and at −8 LUFS). Whether real music
  needs more than this (denser masters hold the limiter longer) is measured when a template
  first plays three decks at once.
- The stagger takes the four decks' steps out of the same blocks (one stretcher per deck;
  a deck's stems are summed before it), but one step, with every deck's stems and effects in
  the same block, is still near a quarter of the block on a loaded machine: the worst block still misses 25 %
  (`docs/acceptance/m10.md`, EN-04). Splitting a step across blocks needs the stretcher's
  split-computation mode, which the Rust wrapper we use does not expose.
- Later in M10 the stretcher's computation was split instead (ADR 0038, amendment): its
  steps no longer land in one block, it reports no step interval, and the stagger is idle.

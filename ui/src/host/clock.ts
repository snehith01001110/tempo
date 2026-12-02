// A steady clock of what is heard (HU-10): turns statuses (ten a second, each up to tens of
// milliseconds late) into the heard output time at any instant, for 60 fps drawing.
//
// Each status gives an offset, heard_s minus its arrival time. A status can be late, never
// early, so the true offset is the largest seen lately. The clock moves toward it by changing
// speed by at most 1 %, never by jumping, unless it is more than 250 ms away (a new session, a
// resume, a stall): then it jumps. With no status for 1.5 s it stops.

/** How long offsets are remembered, ms. */
const WINDOW_MS = 5000;
/** Farther than this from the target, the clock jumps, s. */
const JUMP_S = 0.25;
/** The most the clock's speed may differ from real time while it catches up. */
const SLEW = 0.01;
/** Just after a jump the first offset is a guess (one late status): settle faster, for this
 * long, with this much speed difference. Still smooth: a few percent is not seen. */
const SETTLE_MS = 2000;
const SETTLE_SLEW = 0.05;
/** Without a status for this long the clock stops, ms. */
const STALL_MS = 1500;

export class HeardClock {
  private offsets: { at: number; offset: number }[] = [];
  private offset: number | null = null;
  private lastQuery: number | null = null;
  private lastStatus: number | null = null;
  private session: string | null = null;
  private frozen: number | null = null;
  private jumpedAt = 0;

  /** A status arrived at `atMs` (performance time). */
  push(status: { session_id: string; heard_s: number }, atMs: number) {
    if (status.session_id !== this.session) {
      this.session = status.session_id;
      this.offsets = [];
      this.offset = null;
    }
    this.lastStatus = atMs;
    this.frozen = null;
    this.offsets.push({ at: atMs, offset: status.heard_s - atMs / 1000 });
    while ((this.offsets[0]?.at ?? atMs) < atMs - WINDOW_MS) this.offsets.shift();
  }

  private target(): number | null {
    if (this.offsets.length === 0) return null;
    return Math.max(...this.offsets.map((o) => o.offset));
  }

  /** The heard output time at `atMs`, or null before the first status. */
  time(atMs: number): number | null {
    const target = this.target();
    if (target === null) return null;
    if (this.lastStatus !== null && atMs - this.lastStatus > STALL_MS) {
      if (this.frozen === null)
        this.frozen = (this.offset ?? target) + (this.lastStatus + STALL_MS) / 1000;
      return this.frozen;
    }
    if (this.offset === null || Math.abs(target - this.offset) > JUMP_S) {
      this.offset = target;
      this.jumpedAt = atMs;
    } else if (this.lastQuery !== null) {
      const dt = Math.max(0, atMs - this.lastQuery) / 1000;
      const slew = atMs - this.jumpedAt < SETTLE_MS ? SETTLE_SLEW : SLEW;
      // Never backwards: the offset may fall only as fast as real time runs.
      const step = Math.max(-Math.min(slew, 0.99) * dt, Math.min(slew * dt, target - this.offset));
      this.offset += step;
    }
    this.lastQuery = atMs;
    return this.offset + atMs / 1000;
  }

  /** Milliseconds since the last status, or null. */
  silence(atMs: number): number | null {
    return this.lastStatus === null ? null : atMs - this.lastStatus;
  }
}

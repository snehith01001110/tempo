// The set log (HU-20), a sheet over the show (SH-08): this set's transitions, newest first:
// when, the songs, the technique in words, why it happened, the rating, and whether the
// measurements met every gate, all in words (no colour: colours mean sound over the show).
// Opening one shows its score by part and its predicted and measured numbers. Read only:
// rating stays live.

import { useEffect, useState } from "react";
import { useStatus } from "../../api/hooks.tsx";
import type { SetLogEntry } from "../../api/types.gen.ts";
import { useClient } from "../../app/deps.tsx";
import { clock, trackLabel } from "../../design/format.ts";

import { Button } from "../../design/primitives.tsx";
import { technique } from "../../display/words.ts";
import { fixed, PART_LABELS, PART_ORDER, PartsBar } from "../../host/kit.tsx";
import { useInspect } from "../../show/LiveInspector.tsx";
import s from "./log.module.css";

const CAUSE: Record<SetLogEntry["cause"], string> = {
  planned: "the DJ's choice",
  skip: "Skip",
  sooner: "Skip, sooner",
  request: "a request",
  nudge: "your pick",
  dead_air: "dead-air guard",
};

/** The rating in words: "rated good", "rated bad", or "not rated". */
export function ratingWords(e: Pick<SetLogEntry, "rating">): string {
  if (!e.rating) return "not rated";
  return e.rating.verdict === "up" ? "rated good" : "rated bad";
}

function Detail({ e }: { e: SetLogEntry }) {
  return (
    <div className={s.detail}>
      <PartsBar parts={e.parts} max={Math.max(e.cost, 0.01)} />
      <table className={s.table}>
        <tbody>
          {PART_ORDER.filter((k) => e.parts[k] > 0.0005).map((k) => (
            <tr key={k}>
              <th scope="row">{PART_LABELS[k]}</th>
              <td>{e.parts[k].toFixed(3)}</td>
            </tr>
          ))}
          <tr>
            <th scope="row">predicted</th>
            <td>
              {e.predicted
                ? `dip ${fixed(e.predicted[0], 1)} LU · jump ${fixed(e.predicted[1], 1)} dB`
                : "—"}
            </td>
          </tr>
          <tr>
            <th scope="row">measured</th>
            <td>
              {e.measured
                ? `dip ${fixed(e.measured.hole_lu, 1)} LU · jump ${fixed(e.measured.jump_db, 1)} dB${e.measured.beat_median_ms === null ? "" : ` · beats ${fixed(e.measured.beat_median_ms, 0)} ms`}`
                : "not yet"}
            </td>
          </tr>
          {e.measured && e.measured.failures.length > 0 && (
            <tr>
              <th scope="row">failed</th>
              <td>{e.measured.failures.join("; ")}</td>
            </tr>
          )}
        </tbody>
      </table>
    </div>
  );
}

export function SetLog() {
  const client = useClient();
  const revision = useStatus((st) => st.status?.feedback.set_played ?? 0);
  const rated = useStatus((st) => st.status?.feedback.set_rated ?? 0);
  const [log, setLog] = useState<SetLogEntry[] | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const inspect = useInspect();
  // biome-ignore lint/correctness/useExhaustiveDependencies: refetch when a transition is played or rated
  useEffect(() => {
    let live = true;
    void client
      .getSetLog()
      .then((v) => live && setLog(v.transitions))
      .catch(() => live && setLog([]));
    const t = setInterval(() => {
      void client
        .getSetLog()
        .then((v) => live && setLog(v.transitions))
        .catch(() => undefined);
    }, 10_000);
    return () => {
      live = false;
      clearInterval(t);
    };
  }, [client, revision, rated]);
  return (
    <section aria-label="Transitions this set">
      {log === null && <p className={s.muted}>Loading…</p>}
      {log !== null && log.length === 0 && (
        <p className={s.muted}>No transitions yet in this set.</p>
      )}
      {log !== null && log.length > 0 && (
        <ol className={s.list}>
          {log.map((e) => (
            <li key={e.id} className={s.item}>
              <button
                type="button"
                className={s.row}
                aria-expanded={open === e.id}
                onClick={() => setOpen(open === e.id ? null : e.id)}
              >
                <span className={s.mono}>{clock(e.start_s)}</span>
                <span className={s.songs}>
                  {trackLabel(e.from)} → {trackLabel(e.to)}
                </span>
                <span>{technique(e.template)}</span>
                <span className={s.muted}>{CAUSE[e.cause]}</span>
                <span className={e.rating ? undefined : s.muted}>{ratingWords(e)}</span>
                <span>
                  {e.measured ? (
                    <span className={e.measured.passed ? s.muted : s.miss}>
                      {e.measured.passed ? "gates met" : "gate missed"}
                    </span>
                  ) : (
                    <span className={s.muted}>measuring</span>
                  )}
                </span>
              </button>
              {open === e.id && (
                <>
                  {inspect && <Button onClick={() => inspect(e.id)}>Open in the inspector</Button>}
                  <Detail e={e} />
                </>
              )}
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

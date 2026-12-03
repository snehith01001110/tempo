// Health (HU-18): what the engine reports, each with its unit, and a plain sentence when it is
// not fine. Ratings counted below.

import { shallowEqual, useStatus } from "../../api/hooks.tsx";
import type { MetricsView } from "../../api/types.gen.ts";
import { Panel } from "../../design/primitives.tsx";
import s from "./health.module.css";
import { Licences } from "./Licences.tsx";

interface Row {
  label: string;
  value: string;
  /** Said when the value is not fine. */
  problem: string | null;
}

/** The engine's numbers as rows; exported for tests. */
export function rows(m: MetricsView): Row[] {
  const headroom = m.ring_capacity_frames > 0 ? m.ring_low_frames / m.ring_capacity_frames : 1;
  return [
    {
      label: "Underruns",
      value: String(m.xruns),
      problem: m.xruns > 0 ? "The sound card ran out of audio: a dropout was heard." : null,
    },
    {
      label: "Ring headroom (lowest, last second)",
      value: `${Math.round(headroom * 100)} %`,
      problem:
        headroom < 0.25
          ? "Audio is barely ahead of the sound card: something is slowing the engine."
          : null,
    },
    {
      label: "Block render time, p99",
      value: `${m.render_p99_us} µs of ${m.block_budget_us} µs`,
      problem:
        m.render_p99_us > m.block_budget_us / 2
          ? "Rendering uses more than half its time budget."
          : null,
    },
    {
      label: "Longest block render",
      value: `${m.render_max_us} µs`,
      problem: m.render_max_us > m.block_budget_us ? "One block took longer than real time." : null,
    },
    {
      label: "Limiter, deepest (last second)",
      value: `${m.limiter_reduction_db.toFixed(1)} dB`,
      problem:
        m.limiter_reduction_db > 6 ? "The limiter is working hard: the mix is too hot." : null,
    },
    {
      label: "Output level (momentary)",
      value: `${m.output_lufs.toFixed(1)} LUFS · peak ${m.output_peak_db.toFixed(1)} dBFS`,
      problem: m.output_peak_db > -0.1 ? "The output touches full scale." : null,
    },
    {
      label: "Stretcher re-seeks",
      value: String(m.resyncs),
      problem: m.resyncs > 0 ? "A deck lost sync and re-seeked (a planner bug)." : null,
    },
    {
      label: "Plan errors",
      value: String(m.plan_errors),
      problem:
        m.plan_errors > 0 ? "A plan was not applied, or the dead-air guard stepped in." : null,
    },
    {
      label: "Timelines dropped",
      value: String(m.dropped_timelines),
      problem: m.dropped_timelines > 0 ? "The renderer skipped a plan update." : null,
    },
  ];
}

function Ratings() {
  const f = useStatus((st) => st.status?.feedback ?? null, shallowEqual);
  if (!f) return null;
  return (
    <Panel title="Ratings">
      <p>
        This set: rated {f.set_rated} of {f.set_played} transitions · {f.set_up} up, {f.set_down}{" "}
        down.
      </p>
      <p>
        All sets: rated {f.all_rated} of {f.all_played} · {f.all_up} up, {f.all_down} down.
      </p>
      <p className={s.muted}>
        <code>dj feedback report</code> turns them into approval with intervals, reasons and blind
        spots.
      </p>
    </Panel>
  );
}

export function Health() {
  const m = useStatus((st) => st.status?.metrics ?? null, shallowEqual);
  return (
    <div className={s.grid}>
      <Panel title="Engine">
        {m ? (
          <table className={s.table}>
            <tbody>
              {rows(m).map((r) => (
                <tr key={r.label} className={r.problem ? s.bad : undefined}>
                  <th scope="row">{r.label}</th>
                  <td className={s.value}>{r.value}</td>
                  <td>{r.problem ?? <span className={s.muted}>fine</span>}</td>
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <p className={s.muted}>No engine status yet.</p>
        )}
      </Panel>
      <Ratings />
      <Licences />
    </div>
  );
}

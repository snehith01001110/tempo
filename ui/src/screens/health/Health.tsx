// Health (HU-18), a sheet over the show (SH-08): the fault counters, each with its unit and a
// plain sentence when it is not fine; the budgets of `dj bench` (PF-01) that can be read live,
// as they stand; what runs in the background; the ratings; the product licence when the build
// checks one (RL-08); the licences; and, in the personal build, that it is never to be
// distributed (ADR 0024). In words, not colours (colours mean sound over the show).

import { useEffect, useState } from "react";
import { shallowEqual, useStatus } from "../../api/hooks.tsx";
import type { LibraryStatus, MetricsView } from "../../api/types.gen.ts";
import { useLibrary } from "../../app/library.tsx";
import { trackLabel } from "../../design/format.ts";
import { Panel } from "../../design/primitives.tsx";
import { type ShowStats, showStats } from "../../show/stats.ts";
import s from "./health.module.css";
import { Licences } from "./Licences.tsx";
import { ProductLicence } from "./ProductLicence.tsx";

/** PF-01's render budget: the worst block at most this share of the block's real time. */
export const RENDER_BUDGET_SHARE = 0.25;
/** PF-01's show budget at 3456 × 2234: draw p95, ms. */
export const SHOW_DRAW_P95_MS = 6;
/** PF-01's show budget: frame interval p95, ms. */
export const SHOW_FRAME_P95_MS = 17.5;

interface Row {
  label: string;
  value: string;
  /** Said when the value is not fine. */
  problem: string | null;
}

/** The output device as it is open: rate, channels, conversion, reopens (ADR 0044). */
export function deviceValue(m: MetricsView): string {
  // Older engines (and recordings) do not say.
  if (m.device_rate_hz == null) return m.device_error ? "closed" : "—";
  const parts = [`${m.device_rate_hz.toLocaleString("en-US")} Hz · ${m.device_channels ?? "—"} ch`];
  if (m.device_resampled) parts.push("converted from the engine's rate");
  if ((m.device_reopens ?? 0) > 0)
    parts.push(`reopened ${m.device_reopens} ${m.device_reopens === 1 ? "time" : "times"}`);
  return parts.join(" · ");
}

/** The engine's numbers as rows; exported for tests. */
export function rows(m: MetricsView): Row[] {
  const headroom = m.ring_capacity_frames > 0 ? m.ring_low_frames / m.ring_capacity_frames : 1;
  return [
    {
      label: "Output device",
      value: deviceValue(m),
      problem: m.device_error
        ? `The output device cannot be opened, so nothing plays: ${m.device_error}. The engine ` +
          "keeps trying, and tries at once when another output is chosen in macOS."
        : null,
    },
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

const ms = (v: number | null) => (v === null ? "—" : `${v.toFixed(1)} ms`);

/**
 * The budgets that can be read while the set plays, against PF-01's numbers. Memory and start
 * times are measured from outside the process by `dj bench`, so they are named, not shown.
 */
export function budgets(m: MetricsView | null, show: ShowStats): Row[] {
  const out: Row[] = [];
  if (m && m.block_budget_us > 0) {
    const share = m.render_max_us / m.block_budget_us;
    out.push({
      label: "Render block, worst",
      value: `${m.render_max_us} µs · ${Math.round(share * 100)} % of the block (budget ${Math.round(RENDER_BUDGET_SHARE * 100)} %)`,
      problem: share > RENDER_BUDGET_SHARE ? "Over budget." : null,
    });
  }
  out.push({
    label: "Show, draw time p95 (last 10 s)",
    value: `${ms(show.drawP95)} (budget ${SHOW_DRAW_P95_MS} ms)`,
    problem: show.drawP95 !== null && show.drawP95 > SHOW_DRAW_P95_MS ? "Over budget." : null,
  });
  out.push({
    label: "Show, frame interval p95 (last 10 s)",
    value: `${ms(show.frameP95)} (budget ${SHOW_FRAME_P95_MS} ms)`,
    problem: show.frameP95 !== null && show.frameP95 > SHOW_FRAME_P95_MS ? "Over budget." : null,
  });
  out.push({
    label: "Show, drawing quality",
    value:
      show.level === null
        ? "—"
        : `${show.level} (${show.renderer === "canvas" ? "Canvas 2D" : "WebGL2"})`,
    problem:
      show.level !== null && show.level !== "full"
        ? "The show stepped its quality down to keep the audio safe."
        : null,
  });
  return out;
}

/** What runs in the background, in a line. */
export function background(lib: LibraryStatus | null): string {
  if (!lib) return "—";
  if (lib.state === "analysing")
    return lib.pending === null
      ? "Analysing the music folder."
      : `Analysing the music folder: ${lib.pending} ${lib.pending === 1 ? "track" : "tracks"} to go.`;
  if (lib.pending !== null && lib.pending > 0)
    return `${lib.pending} ${lib.pending === 1 ? "track is" : "tracks are"} still being analysed; each joins the set when it is done. The engine's heavy jobs, in order of right of way:`;
  if (lib.work.length > 0) return "The engine's heavy jobs, in order of right of way:";
  return "Nothing: every track is analysed.";
}

/** Where the stems stand (ST-04), in a line: who separates, how many are ready, which song is
 * being separated now; or why there are none. */
export function stemsLine(lib: LibraryStatus | null): string | null {
  const st = lib?.stems;
  if (!st) return null;
  if (!st.separator) return `Stems: none. ${st.note ?? "No separator in this build."}`;
  const now = st.separating ? `; separating ${trackLabel(st.separating)} now` : "";
  const full = st.full ? " The stem store is full: only the plan and the shortlist are kept." : "";
  return `Stems by ${st.separator}: ${st.ready} of ${st.total} songs ready${now}.${full}`;
}

function Table({ rows: list }: { rows: Row[] }) {
  return (
    <table className={s.table}>
      <tbody>
        {list.map((r) => (
          <tr key={r.label} className={r.problem ? s.bad : undefined}>
            <th scope="row">{r.label}</th>
            <td className={s.value}>{r.value}</td>
            <td>{r.problem ?? <span className={s.muted}>fine</span>}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function Budgets() {
  const metrics = useStatus((st) => st.status?.metrics ?? null, shallowEqual);
  const playing = useStatus((st) => st.status?.playing != null);
  // The engine's numbers mean something only while audio flows.
  const m = playing ? metrics : null;
  const lib = useStatus((st) => st.status?.library ?? null, shallowEqual);
  const [show, setShow] = useState<ShowStats>(() => showStats());
  useEffect(() => {
    const t = setInterval(() => setShow(showStats()), 1000);
    return () => clearInterval(t);
  }, []);
  return (
    <>
      <Panel title="Budgets as they stand" flat>
        <Table rows={budgets(m, show)} />
        <p className={s.muted}>
          Memory and start-up times are measured from outside the engine: run <code>dj bench</code>{" "}
          (or <code>scripts/perf</code>).
        </p>
      </Panel>
      <Panel title="In the background" flat>
        <p>{background(lib)}</p>
        {lib && lib.work.length > 0 && (
          <ol className={s.work} aria-label="Heavy jobs, by right of way">
            {lib.work.map((w) => (
              <li key={w.what}>
                {w.what}:{" "}
                <span className={w.state === "running" ? undefined : s.muted}>{w.state}</span>
              </li>
            ))}
          </ol>
        )}
        {stemsLine(lib) && <p>{stemsLine(lib)}</p>}
      </Panel>
    </>
  );
}

function Ratings() {
  const f = useStatus((st) => st.status?.feedback ?? null, shallowEqual);
  if (!f) return null;
  return (
    <Panel title="Ratings" flat>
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

/** What the personal build's Health says about itself (ADR 0024). */
export const PERSONAL_BUILD_LABEL = "Personal build — not for distribution";

/** The personal build names itself; the sellable build says nothing about its build. */
function Build() {
  const lib = useLibrary();
  if (lib.kind !== "ready" || !lib.library.personal_build) return null;
  return (
    <Panel title="This build" flat>
      <p>{PERSONAL_BUILD_LABEL}</p>
      <p className={s.muted}>
        It may use research-only models, whose terms forbid giving it to anyone else.
      </p>
    </Panel>
  );
}

export function Health() {
  const m = useStatus((st) => st.status?.metrics ?? null, shallowEqual);
  const playing = useStatus((st) => st.status?.playing != null);
  return (
    <div className={s.grid}>
      <Build />
      <Panel title="Engine" flat>
        {!m ? (
          <p className={s.muted}>No engine status yet.</p>
        ) : playing ? (
          <Table rows={rows(m)} />
        ) : (
          // No set, no audio path: zeros here would read as alarms (0 % headroom).
          <p>Idle: nothing is playing, so there is no audio to measure.</p>
        )}
      </Panel>
      <Budgets />
      <Ratings />
      <ProductLicence />
      <Licences />
    </div>
  );
}

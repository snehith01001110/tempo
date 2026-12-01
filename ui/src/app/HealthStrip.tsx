// Engine health at a glance. Anything above zero in the fault counters is a warning: the set
// should run with none.

import { shallowEqual, useStatus } from "../api/hooks.tsx";
import { Stat, type Tone } from "../design/primitives.tsx";
import s from "./shell.module.css";

export function HealthStrip() {
  const m = useStatus((st) => st.status?.metrics ?? null, shallowEqual);
  const playing = useStatus((st) => st.status?.playing != null);
  if (!m) return <section className={s.health} aria-label="Engine health" />;
  if (!playing) {
    // No set, no audio path: zeros here would read as alarms (0% headroom).
    return (
      <section className={s.health} aria-label="Engine health">
        <Stat
          label="Engine"
          value="idle"
          hint="Nothing is playing, so there is no audio to measure"
        />
      </section>
    );
  }
  const fault = (n: number): Tone => (n > 0 ? "danger" : "ok");
  const headroom = m.ring_capacity_frames > 0 ? m.ring_low_frames / m.ring_capacity_frames : 0;
  const load = m.block_budget_us > 0 ? m.render_p99_us / m.block_budget_us : 0;
  return (
    <section className={s.health} aria-label="Engine health">
      <Stat
        label="Underruns"
        value={m.xruns}
        tone={fault(m.xruns)}
        hint="Device underruns since start (audible dropouts)"
      />
      <Stat
        label="Ring headroom"
        value={`${Math.round(headroom * 100)}%`}
        tone={headroom < 0.25 ? "danger" : headroom < 0.5 ? "warn" : "ok"}
        hint="Fewest frames left in the render ring over the last second, against its size"
      />
      <Stat
        label="Render p99"
        value={`${m.render_p99_us} µs`}
        tone={load > 0.5 ? "danger" : load > 0.25 ? "warn" : "ok"}
        hint={`99th percentile block render time against a ${m.block_budget_us} µs budget`}
      />
      <Stat
        label="Limiter"
        value={`${m.limiter_reduction_db.toFixed(1)} dB`}
        tone={m.limiter_reduction_db > 3 ? "warn" : "neutral"}
        hint="Deepest limiter gain reduction over the last second"
      />
      <Stat
        label="Resyncs"
        value={m.resyncs}
        tone={fault(m.resyncs)}
        hint="Stretcher re-seeks (each a planner bug)"
      />
      <Stat
        label="Plan errors"
        value={m.plan_errors}
        tone={fault(m.plan_errors)}
        hint="Plans not applied, and dead-air interventions"
      />
    </section>
  );
}

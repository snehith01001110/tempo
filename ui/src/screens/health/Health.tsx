import { useStatus } from "../../api/hooks.tsx";
import { Panel } from "../../design/primitives.tsx";

/** Played and rated transitions, this set and in all (FB-08). Intervals are the report's job. */
function Ratings() {
  const f = useStatus((s) => s.status?.feedback ?? null);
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
      <p>
        <code>dj feedback report</code> turns them into approval with intervals, reasons and blind
        spots.
      </p>
    </Panel>
  );
}

/** Placeholder until the health screen (metrics over time) after the groundwork. */
export function Health() {
  return (
    <>
      <Ratings />
      <Panel title="Health">
        <p>The strip below shows the engine's health now. History and charts come next.</p>
      </Panel>
    </>
  );
}

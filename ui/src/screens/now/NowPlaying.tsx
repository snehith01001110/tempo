import { useStatus } from "../../api/hooks.tsx";
import { trackLabel } from "../../design/format.ts";
import { Panel } from "../../design/primitives.tsx";

/** The playing track (filled out in UI-17). */
export function NowPlaying() {
  const track = useStatus((s) => s.status?.playing?.track ?? null);
  return (
    <Panel title="Now playing">
      <p>{track ? trackLabel(track) : "Nothing yet"}</p>
    </Panel>
  );
}

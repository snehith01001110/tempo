import { useLibrary } from "../../app/library.tsx";
import { Panel } from "../../design/primitives.tsx";

/** Placeholder until the library screen (after the groundwork): proves the endpoint is wired. */
export function Library() {
  const lib = useLibrary();
  return (
    <Panel title="Library">
      {lib.kind === "loading" && <p>Loading the library…</p>}
      {lib.kind === "error" && <p role="alert">Could not load the library: {lib.message}</p>}
      {lib.kind === "ready" && (
        <p>{lib.library.tracks.length} playable tracks. Browsing and requests come next.</p>
      )}
    </Panel>
  );
}

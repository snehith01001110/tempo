import { useEffect, useState } from "react";

type Loaded =
  | { kind: "loading" }
  | { kind: "ok"; track: string | null }
  | { kind: "error"; message: string };

/** Placeholder: proves the page reaches the engine through the proxy (UI-07). */
export function App() {
  const [state, setState] = useState<Loaded>({ kind: "loading" });
  useEffect(() => {
    const controller = new AbortController();
    fetch("/v1/status", { signal: controller.signal })
      .then(async (res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        const body = (await res.json()) as { playing: { track: { name: string } } | null };
        setState({ kind: "ok", track: body.playing?.track.name ?? null });
      })
      .catch((err: unknown) => {
        if (controller.signal.aborted) return;
        setState({ kind: "error", message: err instanceof Error ? err.message : String(err) });
      });
    return () => controller.abort();
  }, []);
  return (
    <main>
      <h1>dj</h1>
      {state.kind === "loading" && <p>Connecting…</p>}
      {state.kind === "ok" && <p>Now playing: {state.track ?? "nothing yet"}</p>}
      {state.kind === "error" && <p role="alert">Engine unreachable: {state.message}</p>}
    </main>
  );
}

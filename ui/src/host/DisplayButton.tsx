// "Open display" (HU-09): opens the room display as its own window (on the other screen when
// the browser can place it), and says where it is: open, fullscreen, its size. "Identify"
// shows a large label on it for three seconds.

import { useEffect, useRef, useState } from "react";
import { Button } from "../design/primitives.tsx";
import { type HostLink, openDisplay, openLink } from "./channel.ts";

export function DisplayButton() {
  const [state, setState] = useState<{ fullscreen: boolean; width: number; height: number } | null>(
    null,
  );
  // Opened inside the effect and closed by its own clean-up (SH-01).
  const link = useRef<HostLink | null>(null);
  useEffect(() => {
    const l = openLink((m) => {
      if (m.kind === "presence") {
        setState({ fullscreen: m.fullscreen, width: m.width, height: m.height });
      }
    });
    link.current = l;
    l?.post({ kind: "ask" });
    return () => {
      l?.close();
      if (link.current === l) link.current = null;
    };
  }, []);
  return (
    <span style={{ display: "inline-flex", gap: "var(--space-2)", alignItems: "center" }}>
      <Button onClick={() => void openDisplay()}>{state ? "Display" : "Open display"}</Button>
      {state && (
        <>
          <span
            style={{ fontSize: "var(--text-sm)", color: "var(--color-text-muted)" }}
            role="status"
          >
            {state.fullscreen ? "fullscreen" : "windowed"} · {state.width} × {state.height}
          </span>
          <Button onClick={() => link.current?.post({ kind: "identify" })}>Identify</Button>
        </>
      )}
    </span>
  );
}

// "Open display" (HU-09): opens the room display as its own window (on the other screen when
// the browser can place it), and says where it is: open, fullscreen, its size. "Identify"
// shows a large label on it for three seconds.

import { useEffect, useState } from "react";
import { Button } from "../design/primitives.tsx";
import { channel, type HostMessage, openDisplay } from "./channel.ts";

export function DisplayButton() {
  const [state, setState] = useState<{ fullscreen: boolean; width: number; height: number } | null>(
    null,
  );
  const [ch] = useState(channel);
  useEffect(() => {
    if (!ch) return;
    ch.onmessage = (e: MessageEvent<HostMessage>) => {
      if (e.data.kind === "presence") {
        setState({ fullscreen: e.data.fullscreen, width: e.data.width, height: e.data.height });
      }
    };
    ch.postMessage({ kind: "ask" } satisfies HostMessage);
    return () => ch.close();
  }, [ch]);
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
          <Button onClick={() => ch?.postMessage({ kind: "identify" } satisfies HostMessage)}>
            Identify
          </Button>
        </>
      )}
    </span>
  );
}

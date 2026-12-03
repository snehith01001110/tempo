// The show on the fixture set, for the mock-ups, the look book and the frame budget (SH-03):
// `#/mock/show` in a kit build. The query sets what is drawn:
// `?story=blend|cut&at=<output s>&hold=1&renderer=webgl|canvas&level=<0..5>&pulse=0&unmatched=1&reduce=1`.
// With `hold=1` it draws the frame at `at` and stops; without, it plays on from `at`.

import { useEffect, useMemo } from "react";
import { fixtureVisuals, lookbook, onTheBar, type Story, storyAt } from "./lookbook.ts";
import { ShowCanvas } from "./ShowCanvas.tsx";
import { frozenAt } from "./scene.ts";

export function ShowFrame({ search }: { search: string }) {
  const q = useMemo(() => new URLSearchParams(search), [search]);
  const { at, hold } = frozenAt(search);
  const story: Story = q.get("story") === "cut" ? "cut" : "blend";
  const input = useMemo(
    () =>
      storyAt(fixtureVisuals(), story, {
        unmatched: q.get("unmatched") === "1",
        reduceMotion: q.get("reduce") === "1",
      }),
    [story, q],
  );
  const clock = useMemo(() => {
    const from = at ?? 0;
    if (hold) return () => from;
    const start = performance.now();
    return () => from + (performance.now() - start) / 1000;
  }, [at, hold]);
  // The look book's frames and a bar line, for the end-to-end checks (SH-03).
  useEffect(() => {
    const v = fixtureVisuals();
    (window as unknown as { __djLookbook: unknown }).__djLookbook = {
      frames: lookbook(v),
      bar: onTheBar(v),
    };
  }, []);
  const r = q.get("renderer");
  const level = Number(q.get("level") ?? "0");
  return (
    <main style={{ position: "fixed", inset: 0 }}>
      <ShowCanvas
        input={input}
        clock={clock}
        hold={hold}
        renderer={r === "canvas" || r === "webgl" ? r : "auto"}
        level={Number.isFinite(level) ? level : 0}
        noPulse={q.get("pulse") === "0"}
      />
    </main>
  );
}

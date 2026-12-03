// The show on the fixture set, for the mock-ups, the look book and the frame budget (SH-03,
// SH-04): `#/mock/show` in a kit build. The query sets what is drawn:
// `?story=blend|cut&at=<output s>&hold=1&renderer=webgl|canvas&level=<0..5>&pulse=0&unmatched=1&reduce=1`.
// With `hold=1` it draws the frame at `at` and stops; without, it plays on from `at`.
// `hud=1` adds the words over the show (title, countdown, song strip) as the console shows
// them; `tags=1` gives the songs a long title and an artist; `state=empty|analysing|ready|
// failed|stopped|lost` shows a still state (stopped and lost over the picture at `at`).

import { useCallback, useEffect, useMemo } from "react";
import { LostVeil } from "../display/Other.tsx";
import { plainInput } from "./live.ts";
import { fixtureVisuals, lookbook, onTheBar, type Story, storyAt } from "./lookbook.ts";
import { ShowCanvas } from "./ShowCanvas.tsx";
import { Stage } from "./Stage.tsx";
import { Still, type StillKind } from "./Still.tsx";
import { frozenAt } from "./scene.ts";

const STILLS: StillKind[] = ["empty", "analysing", "ready", "failed", "stopped"];

/** Fixture songs with the tags a real library has: a long title and an artist (fictional). */
function tagged() {
  const v = fixtureVisuals();
  let n = 0;
  for (const [id, d] of v.details) {
    n += 1;
    v.details.set(id, {
      ...d,
      track: {
        ...d.track,
        title: `A Song Title Long Enough To Need An Ellipsis, Part ${n} (Extended Mix)`,
        artist: `The Fixture Ensemble ${n}`,
      },
    });
  }
  return v;
}

export function ShowFrame({ search }: { search: string }) {
  const q = useMemo(() => new URLSearchParams(search), [search]);
  const { at, hold } = frozenAt(search);
  const story: Story = q.get("story") === "cut" ? "cut" : "blend";
  const input = useMemo(
    () =>
      storyAt(q.get("tags") === "1" ? tagged() : fixtureVisuals(), story, {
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
  const renderer = r === "canvas" || r === "webgl" ? r : "auto";
  const state = q.get("state");
  const plain = useMemo(() => plainInput(), []);
  const plainFn = useCallback(() => plain, [plain]);
  const zero = useCallback(() => 0, []);
  const next = useMemo(() => {
    const i = input(at ?? 0);
    const tr = i.next ? i.transitions.find((x) => x.id === i.next?.id) : undefined;
    return tr ? { start_s: tr.start_s, skipping: i.next?.skipping ?? false } : null;
  }, [input, at]);

  if (state === "lost" || (state && STILLS.includes(state as StillKind))) {
    const kind = state as StillKind | "lost";
    const overPicture = kind === "stopped" || kind === "lost";
    const still =
      kind === "lost" ? null : (
        <Still
          kind={kind}
          folder="/Users/dj/Music/Friday"
          pending={kind === "analysing" ? 12 : null}
          message={kind === "failed" ? "no playable tracks in the folder" : null}
        />
      );
    return (
      <main style={{ position: "fixed", inset: 0 }}>
        <Stage
          input={overPicture ? input : plainFn}
          clock={overPicture ? clock : zero}
          hold
          next={kind === "lost" ? next : null}
          renderer={renderer}
          dimmed={overPicture}
          words={kind === "lost"}
          hudChildren={still}
        />
        {kind === "lost" && <LostVeil />}
      </main>
    );
  }
  if (q.get("hud") === "1") {
    return (
      <main style={{ position: "fixed", inset: 0 }}>
        <Stage
          input={input}
          clock={clock}
          hold={hold}
          next={next}
          renderer={renderer}
          level={Number.isFinite(level) ? level : 0}
          noPulse={q.get("pulse") === "0"}
        />
      </main>
    );
  }
  return (
    <main style={{ position: "fixed", inset: 0 }}>
      <ShowCanvas
        input={input}
        clock={clock}
        hold={hold}
        renderer={renderer}
        level={Number.isFinite(level) ? level : 0}
        noPulse={q.get("pulse") === "0"}
      />
    </main>
  );
}

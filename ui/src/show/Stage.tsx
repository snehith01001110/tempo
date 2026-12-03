// The show on one screen (SH-04): the canvas, and the words over it. Used by the console's main
// route, the room display (`#/display`, with no controls) and the frozen frames. The canvas
// draws every frame from the clock; the words are worked out ten times a second (or once, for
// a frozen frame) from the same input.

import { type ReactNode, useEffect, useRef, useState } from "react";
import type { Waveform } from "../waveform/data.ts";
import type { RendererKind } from "./governor.ts";
import { Hud } from "./Hud.tsx";
import { type HudFacts, type HudModel, hudOf } from "./hud.ts";
import { ShowCanvas } from "./ShowCanvas.tsx";
import { glance, type SceneInput } from "./scene.ts";
import s from "./show.module.css";

/** How often the words are worked out while the show runs, ms. */
const WORDS_MS = 100;

export interface StageProps {
  input: (t: number) => SceneInput;
  clock: () => number;
  hold?: boolean;
  /** The next transition's start, and whether it is a pending skip. */
  next: HudFacts["next"];
  /** The playing song from the status, named until the scene knows it (read each time). */
  fallback?: () => HudFacts["fallback"];
  renderer?: RendererKind | "auto";
  level?: number;
  noPulse?: boolean;
  xruns?: () => number | null;
  /** The picture dimmed: stopped, or the connection lost. */
  dimmed?: boolean;
  /** The words over the show (title, countdown, strip); off under a still state. */
  words?: boolean;
  /** Inside the "Now playing" region (still states). */
  hudChildren?: ReactNode;
  /** Over the show (controls, captions). */
  children?: ReactNode;
}

/** What the words show, as a string: they are set again only when it changes. */
const keyOf = (m: HudModel) =>
  [
    m.track?.id,
    m.track?.title,
    m.art,
    m.bpm?.toFixed(1),
    m.key,
    m.leftS === null ? "" : Math.floor(m.leftS),
    m.next.inS === null ? "" : Math.ceil(m.next.inS),
    m.next.bars,
    m.next.skipping,
    m.strip?.detail?.track.id,
    m.strip?.position.toFixed(1),
    m.strip?.exit,
  ].join("|");

export function Stage(p: StageProps) {
  const props = useRef(p);
  props.current = p;
  const [words, setWords] = useState<{ m: HudModel; w: Waveform | null } | null>(null);
  const shown = useRef("");
  // biome-ignore lint/correctness/useExhaustiveDependencies: new inputs are worked out at once
  useEffect(() => {
    const work = () => {
      const pr = props.current;
      const t = pr.clock();
      const input = pr.input(t);
      const m = hudOf(glance(input), input.visuals, {
        t,
        next: pr.next,
        fallback: pr.fallback?.() ?? null,
      });
      const id = m.strip?.detail?.track.id;
      const w = id ? (input.visuals.waveforms.get(id) ?? null) : null;
      const k = `${keyOf(m)}|${w ? "w" : ""}`;
      if (k !== shown.current) {
        shown.current = k;
        setWords({ m, w });
      }
    };
    work();
    if (p.hold) return;
    const timer = setInterval(work, WORDS_MS);
    return () => clearInterval(timer);
  }, [p.hold, p.input, p.next, p.fallback]);
  return (
    <div className={s.stage} data-dimmed={p.dimmed ?? false}>
      <ShowCanvas
        input={p.input}
        clock={p.clock}
        {...(p.hold === undefined ? {} : { hold: p.hold })}
        {...(p.renderer === undefined ? {} : { renderer: p.renderer })}
        {...(p.level === undefined ? {} : { level: p.level })}
        {...(p.noPulse === undefined ? {} : { noPulse: p.noPulse })}
        {...(p.xruns === undefined ? {} : { xruns: p.xruns })}
      />
      {words && p.words !== false && (
        <Hud model={words.m} waveform={words.w}>
          {p.hudChildren}
        </Hud>
      )}
      {(!words || p.words === false) && p.hudChildren && (
        <section className={s.hud} aria-label="Now playing">
          {p.hudChildren}
        </section>
      )}
      {p.children}
    </div>
  );
}

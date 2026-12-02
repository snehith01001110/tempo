// A canvas drawing one or two decks (HU-11). With `time` it draws that instant once (scenes
// frozen for mock-ups and tests); with `clock` it draws every animation frame, and stops while
// the page is hidden. Lane labels are DOM, beside the canvas.

import { useEffect, useRef } from "react";
import { recordDraw, recordFrame } from "../host/perf.ts";
import { palette } from "./palette.ts";
import { type DeckInput, drawDecks } from "./render.ts";
import s from "./waveform.module.css";

export interface DeckCanvasProps {
  decks: DeckInput[];
  /** Seconds across the width. */
  seconds: number;
  /** Playhead, 0..1 of the width. */
  playhead?: number;
  /** A fixed output time to draw. */
  time?: number;
  /** Or the output time now, read every frame. */
  clock?: () => number;
  /** Called with each frame's draw time in ms (HU-21 reads it). */
  onDraw?: (ms: number) => void;
  label?: string;
}

export function DeckCanvas({
  decks,
  seconds,
  playhead = 1 / 3,
  time,
  clock,
  onDraw,
  label,
}: DeckCanvasProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d", { alpha: true });
    if (!ctx) return;
    const colours = palette(canvas);
    let frame = 0;
    let size = { w: 0, h: 0, dpr: 1 };
    const resize = () => {
      const r = canvas.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      if (r.width !== size.w || r.height !== size.h || dpr !== size.dpr) {
        size = { w: r.width, h: r.height, dpr };
        canvas.width = Math.round(r.width * dpr);
        canvas.height = Math.round(r.height * dpr);
      }
      ctx.setTransform(size.dpr, 0, 0, size.dpr, 0, 0);
    };
    const draw = (t: number) => {
      resize();
      if (size.w === 0) return;
      const started = performance.now();
      drawDecks(ctx, decks, { width: size.w, height: size.h, seconds, playhead }, t, colours);
      const ms = performance.now() - started;
      recordDraw(ms);
      onDraw?.(ms);
    };
    if (time !== undefined || !clock) {
      draw(time ?? 0);
      return;
    }
    let last = 0;
    const loop = (now: number) => {
      if (!document.hidden) {
        draw(clock());
        if (last > 0) recordFrame(now - last);
        last = now;
      } else {
        last = 0;
      }
      frame = requestAnimationFrame(loop);
    };
    frame = requestAnimationFrame(loop);
    return () => cancelAnimationFrame(frame);
  }, [decks, seconds, playhead, time, clock, onDraw]);
  return (
    <canvas
      ref={ref}
      className={s.canvas}
      role="img"
      aria-label={label ?? "Waveform"}
      data-testid="deck-canvas"
    />
  );
}

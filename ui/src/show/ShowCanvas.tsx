// The show's canvas (SH-03): each frame it describes the scene at the clock's time, projects
// it, and hands it to a renderer (WebGL2, or Canvas 2D) chosen by the governor. Words (bar
// numbers, section names, the gate's caption) are DOM elements placed from the projection.
// With `hold` it draws one frame and stops (frozen frames). Drawing stops while the page is
// hidden. A lost WebGL context falls back to Canvas 2D.

import { useEffect, useRef, useState } from "react";
import { recordDraw, recordFrame, setPerfScene } from "../host/perf.ts";
import { LANE_TOKEN } from "../waveform/palette.ts";
import { canvasRenderer, type ShowRenderer } from "./canvas2d.ts";
import { Governor, LEVELS, type RendererKind } from "./governor.ts";
import { DEFAULT_PALETTE, type Frame, hexRgb, project, type ShowPalette } from "./project.ts";
import { describeScene, type Scene, type SceneInput } from "./scene.ts";
import s from "./show.module.css";
import { noteFrame, noteLevel } from "./stats.ts";
import { webglRenderer } from "./webgl.ts";

export interface ShowCanvasProps {
  /** What the show draws at output time t. */
  input: (t: number) => SceneInput;
  /** The output time now. */
  clock: () => number;
  /** Draw one frame and stop. */
  hold?: boolean;
  /** Start on this renderer ("auto": WebGL2 when it can). */
  renderer?: RendererKind | "auto";
  /** Start at this governor level. */
  level?: number;
  /** Leave the pulse out (the pulse-limit check). */
  noPulse?: boolean;
  /** The engine's underrun counter, read each frame. */
  xruns?: () => number | null;
  label?: string;
  /** A click on the gate (from the last frame drawn). */
  onGate?: () => void;
}

/** What tests read and steer (`window.__djShow`). */
export interface ShowHandle {
  renderer: RendererKind;
  level: number;
  frame: Frame | null;
  scene: Scene | null;
  /** Frames drawn so far. */
  frames: number;
  force(level: number): void;
}

declare global {
  interface Window {
    __djShow?: ShowHandle;
  }
}

function showPalette(el: Element): ShowPalette {
  if (typeof getComputedStyle !== "function") return DEFAULT_PALETTE;
  const css = getComputedStyle(el);
  const lanes = { ...DEFAULT_PALETTE.lanes };
  for (const k of Object.keys(lanes) as (keyof typeof lanes)[]) {
    const v = css.getPropertyValue(LANE_TOKEN[k]).trim();
    if (/^#[0-9a-f]{6}$/i.test(v)) lanes[k] = hexRgb(v);
  }
  return { lanes };
}

export function ShowCanvas(p: ShowCanvasProps) {
  const box = useRef<HTMLDivElement>(null);
  const words = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const governor = useRef<Governor | null>(null);
  if (!governor.current) governor.current = new Governor(0, p.level ?? 0);
  const [kind, setKind] = useState<RendererKind>(() => {
    if (p.renderer === "canvas") {
      governor.current?.noWebgl(0);
      return "canvas";
    }
    return governor.current?.quality.renderer ?? "webgl";
  });
  const props = useRef(p);
  props.current = p;

  useEffect(() => {
    const el = canvas.current;
    const g = governor.current;
    if (!el || !g) return;
    const now0 = performance.now();
    let r: ShowRenderer | null =
      kind === "webgl" ? webglRenderer(el, { preserve: p.hold ?? false }) : null;
    if (kind === "webgl" && !r) {
      g.noWebgl(now0);
      setKind("canvas");
      return;
    }
    if (!r) r = canvasRenderer(el);
    if (!r) return;
    const renderer = r;
    const pal = showPalette(el);
    setPerfScene("show");
    let raf = 0;
    let last = 0;
    let lastDraw = 0;
    let lastXruns: number | null = null;
    let lastDrawMs = 0;
    let lost = false;
    const handle: ShowHandle = {
      renderer: kind,
      level: g.level,
      frame: null,
      scene: null,
      frames: 0,
      force(level) {
        g.force(level, performance.now());
        handle.level = g.level;
        if (g.quality.renderer !== kind) setKind(g.quality.renderer);
        else if (props.current.hold) draw();
      },
    };
    window.__djShow = handle;
    const onLost = (e: Event) => {
      e.preventDefault();
      lost = true;
      g.noWebgl(performance.now());
      setKind("canvas");
    };
    el.addEventListener("webglcontextlost", onLost);

    const draw = () => {
      const b = box.current;
      if (!b || lost) return;
      const width = b.clientWidth;
      const height = b.clientHeight;
      if (width === 0 || height === 0) return;
      const started = performance.now();
      const pr = props.current;
      const scene = describeScene(pr.input(pr.clock()));
      const frame = project(scene, { width, height }, pal);
      const q = g.quality;
      renderer.draw(frame, {
        ratio: Math.min(window.devicePixelRatio || 1, q.pixelRatio),
        bloom: q.bloom,
        noPulse: pr.noPulse ?? false,
      });
      lastDrawMs = performance.now() - started;
      recordDraw(lastDrawMs);
      placeWords(words.current, frame, scene);
      handle.frame = frame;
      handle.scene = scene;
      handle.level = g.level;
      handle.frames += 1;
      b.dataset.level = LEVELS[g.level]?.name ?? "";
    };

    const loop = (now: number) => {
      raf = requestAnimationFrame(loop);
      if (document.hidden) {
        last = 0;
        return;
      }
      const q = g.quality;
      if (q.fps < 60 && now - lastDraw < 1000 / q.fps - 4) return;
      lastDraw = now;
      draw();
      const x = props.current.xruns?.() ?? null;
      if (x !== null && lastXruns !== null && x > lastXruns) g.underrun(now);
      lastXruns = x;
      noteFrame(lastDrawMs, last > 0 ? now - last : null);
      noteLevel(LEVELS[g.level]?.name ?? "", kind);
      if (last > 0) {
        const interval = now - last;
        recordFrame(interval);
        if (g.frame(interval, now) && g.quality.renderer !== kind) setKind(g.quality.renderer);
      }
      last = now;
    };
    if (p.hold) draw();
    else raf = requestAnimationFrame(loop);
    return () => {
      cancelAnimationFrame(raf);
      el.removeEventListener("webglcontextlost", onLost);
      renderer.destroy();
      if (window.__djShow === handle) delete window.__djShow;
    };
  }, [kind, p.hold]);

  return (
    <div ref={box} className={s.show} data-renderer={kind}>
      <canvas
        key={kind}
        ref={canvas}
        {...(p.onGate
          ? {
              onClick: (e: React.MouseEvent<HTMLCanvasElement>) => {
                if (onGateAt(window.__djShow?.frame ?? null, e)) p.onGate?.();
              },
              onPointerMove: (e: React.PointerEvent<HTMLCanvasElement>) => {
                e.currentTarget.style.cursor = onGateAt(window.__djShow?.frame ?? null, e)
                  ? "pointer"
                  : "";
              },
            }
          : {})}
        className={s.canvas}
        role="img"
        aria-label={p.label ?? "The music as a landscape"}
      />
      <div ref={words} className={s.words} aria-hidden="true" />
    </div>
  );
}

/** The pointer is on the gate (its posts, its arch and its caption, with a margin). */
function onGateAt(
  f: Frame | null,
  e: { clientX: number; clientY: number; currentTarget: Element },
) {
  const g = f?.gate;
  if (!g) return false;
  const r = e.currentTarget.getBoundingClientRect();
  const x = e.clientX - r.left;
  const y = e.clientY - r.top;
  return x >= g.x0 - 12 && x <= g.x1 + 12 && y >= g.y - g.height - 32 && y <= g.y + 12;
}

/** Places the scene's words over the canvas, reusing their elements. */
function placeWords(el: HTMLDivElement | null, f: Frame, scene: Scene) {
  if (!el) return;
  const items: {
    text: string;
    x: number;
    y: number;
    size: number;
    opacity: number;
    cls: string;
    align: string;
    kind: string;
  }[] = f.labels.map((l) => ({
    text: l.text,
    x: l.x,
    y: l.y,
    size: l.size,
    opacity: l.opacity,
    cls: (l.kind === "bar" ? s.bar : l.kind === "repeat" ? s.repeat : s.section) ?? "",
    align: l.align,
    kind: l.kind,
  }));
  if (f.gate && scene.gate) {
    const g = scene.gate;
    const left = Math.ceil(g.inS);
    const time = `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
    // A skip says so and counts down in time; a planned mix counts in bars (section 2.3).
    const when = g.skipping
      ? ` · in ${time}`
      : g.barsUntil === null
        ? ""
        : ` · in ${g.barsUntil} ${g.barsUntil === 1 ? "bar" : "bars"}`;
    items.push({
      text: `${g.skipping ? "Skipping · " : ""}${g.label}${when}`,
      x: (f.gate.x0 + f.gate.x1) / 2,
      y: f.gate.y - f.gate.height - 6,
      size: Math.max(12, Math.min(18, f.gate.height / 8)),
      opacity: 1,
      cls: (g.skipping ? `${s.gate} ${s.warn}` : s.gate) ?? "",
      align: "center",
      kind: "gate",
    });
  }
  while (el.childElementCount < items.length) el.appendChild(document.createElement("span"));
  for (let i = 0; i < el.childElementCount; i++) {
    const node = el.children[i] as HTMLSpanElement;
    const it = items[i];
    if (!it) {
      node.style.display = "none";
      continue;
    }
    if (node.textContent !== it.text) node.textContent = it.text;
    if (node.className !== it.cls) node.className = it.cls;
    if (node.dataset.kind !== it.kind) node.dataset.kind = it.kind;
    const shift = it.align === "right" ? "-100%" : it.align === "center" ? "-50%" : "0";
    node.style.display = "";
    node.style.fontSize = `${it.size.toFixed(1)}px`;
    node.style.opacity = it.opacity.toFixed(3);
    node.style.transform = `translate(${it.x.toFixed(1)}px, ${it.y.toFixed(1)}px) translate(${shift}, -100%)`;
  }
}

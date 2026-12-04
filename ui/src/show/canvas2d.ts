// The Canvas 2D renderer of the show (SH-03): the fallback, and the governor's last step. It
// draws exactly what `project` returned, in the same order as the WebGL renderer, without the
// bloom: the plain, the horizon band, every ridge far to near (its sung line, fill, then line),
// the now line, the gate, then the pulse.

import {
  DEFAULT_PALETTE,
  type Frame,
  PLAIN_BOTTOM,
  PLAIN_HORIZON,
  type ProjectedRidge,
} from "./project.ts";

/** What both renderers offer the frame loop. */
export interface ShowRenderer {
  kind: "webgl" | "canvas";
  /** Draws one frame. `ratio` device pixels per CSS pixel; `bloom` 0 for none. */
  draw(frame: Frame, opts: DrawOptions): void;
  destroy(): void;
}

export interface DrawOptions {
  ratio: number;
  bloom: number;
  /** Leave the pulse out (the pulse-limit check compares with and without it). */
  noPulse?: boolean;
}

/** Light on the plain: lines, the now line and the gate. Shared by both renderers. */
export const NOW_LINE = { rgb: [0.93, 0.95, 0.97] as const, alpha: 0.75, width: 1.5 };
/** A moment landing brightens the now line to full and makes it up to three times as thick. */
export const nowAlpha = (light: number) => NOW_LINE.alpha + (1 - NOW_LINE.alpha) * light;
export const nowWidth = (light: number) => NOW_LINE.width * (1 + 2 * light);
export const GATE = {
  rgb: [0.93, 0.95, 0.97] as const,
  warn: [0.96, 0.75, 0.31] as const,
  alpha: 0.55,
  width: 1.5,
};
/** The pulse's light: a warm white, no lane colour. */
export const PULSE_RGB = [1, 0.96, 0.88] as const;
/** The horizon band: neutral light, from 0.02 to 0.1 of white with the output level. */
export const horizonAlpha = (level: number) => 0.02 + 0.08 * level;
/** A line's soft edge: a faint band this wide on each side, at this share of its light. */
export const SOFT_PX = 3;
export const SOFT_ALPHA = 0.25;
/** A ridge a reverb washes (SH-10, section 2.3: "the ridges losing their edges"): its soft
 * edge widens by up to this many pixels and its core fades by up to this share, with the send. */
export const WASH_PX = 8;
export const WASH_CORE = 0.6;
/** Where the terrain is flat, a bar line still shows this much of itself. */
export const BAR_FLOOR = 0.45;
/** A sung line along the spine (SH-10): the vocals' lane colour, the one kind of sound it is. */
export const THREAD_RGB = DEFAULT_PALETTE.lanes.vocals;

const css = (rgb: readonly number[], a: number) =>
  `rgba(${Math.round((rgb[0] ?? 0) * 255)},${Math.round((rgb[1] ?? 0) * 255)},${Math.round(
    (rgb[2] ?? 0) * 255,
  )},${a.toFixed(3)})`;

/** Alpha of ridge point `i`: its brightness where raised; bar lines keep a floor. */
export function pointAlpha(r: ProjectedRidge, i: number): number {
  const raised = r.raised[i] ?? 0;
  return r.brightness * (r.fullWidth ? Math.max(BAR_FLOOR, raised) : raised);
}

export function canvasRenderer(canvas: HTMLCanvasElement): ShowRenderer | null {
  const ctx = canvas.getContext("2d", { alpha: false });
  if (!ctx) return null;
  return {
    kind: "canvas",
    draw(f, o) {
      const w = Math.round(f.width * o.ratio);
      const h = Math.round(f.height * o.ratio);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      ctx.setTransform(o.ratio, 0, 0, o.ratio, 0, 0);
      // The plain: dark above the horizon too, brightest blue at it.
      const g = ctx.createLinearGradient(0, 0, 0, f.height);
      g.addColorStop(0, PLAIN_BOTTOM);
      g.addColorStop(f.horizonY / f.height, PLAIN_HORIZON);
      g.addColorStop(1, PLAIN_BOTTOM);
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, f.width, f.height);
      // The horizon band.
      const band = f.height * 0.024;
      const hb = ctx.createLinearGradient(0, f.horizonY - band, 0, f.horizonY + band);
      const a = horizonAlpha(f.horizon);
      hb.addColorStop(0, "rgba(238,242,247,0)");
      hb.addColorStop(0.5, `rgba(238,242,247,${a.toFixed(3)})`);
      hb.addColorStop(1, "rgba(238,242,247,0)");
      ctx.fillStyle = hb;
      ctx.fillRect(0, f.horizonY - band, f.width, 2 * band);
      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      for (const r of f.ridges) {
        const n = r.points.length / 2;
        const x0 = r.points[0] ?? 0;
        const x1 = r.points[r.points.length - 2] ?? 0;
        if (x1 < 0 || x0 > f.width) continue;
        // The sung line from the song's previous ridge, under this ridge's fill.
        const th = r.thread;
        if (th && th.alpha > 0) {
          ctx.strokeStyle = css(THREAD_RGB, th.alpha);
          ctx.beginPath();
          ctx.moveTo(th.x0, th.y0);
          ctx.lineTo(th.x1, th.y1);
          ctx.globalAlpha = SOFT_ALPHA;
          ctx.lineWidth = th.width + 2 * SOFT_PX;
          ctx.stroke();
          ctx.globalAlpha = 1;
          ctx.lineWidth = th.width;
          ctx.stroke();
        }
        // Fill: hides the ridges behind.
        ctx.beginPath();
        ctx.moveTo(x0, r.baseY);
        for (let i = 0; i < n; i++) ctx.lineTo(r.points[i * 2] ?? 0, r.points[i * 2 + 1] ?? 0);
        ctx.lineTo(x1, r.baseY);
        ctx.closePath();
        ctx.fillStyle = css(r.fill, 1);
        ctx.fill();
        // Line: colour and alpha per point, through a horizontal gradient.
        const span = x1 - x0;
        if (span <= 0) continue;
        const lg = ctx.createLinearGradient(x0, 0, x1, 0);
        for (let i = 0; i < n; i++) {
          const stop = ((r.points[i * 2] ?? 0) - x0) / span;
          lg.addColorStop(
            Math.max(0, Math.min(1, stop)),
            css(
              [r.colours[i * 3] ?? 0, r.colours[i * 3 + 1] ?? 0, r.colours[i * 3 + 2] ?? 0],
              pointAlpha(r, i),
            ),
          );
        }
        ctx.strokeStyle = lg;
        ctx.beginPath();
        ctx.moveTo(x0, r.points[1] ?? 0);
        for (let i = 1; i < n; i++) ctx.lineTo(r.points[i * 2] ?? 0, r.points[i * 2 + 1] ?? 0);
        // The soft edge, then the line; a washed ridge's edge is wider and its core fainter.
        ctx.globalAlpha = SOFT_ALPHA * (1 + r.wash);
        ctx.lineWidth = r.lineWidth + 2 * (SOFT_PX + WASH_PX * r.wash);
        ctx.stroke();
        ctx.globalAlpha = 1 - WASH_CORE * r.wash;
        ctx.lineWidth = r.lineWidth;
        ctx.stroke();
        ctx.globalAlpha = 1;
      }
      // The now line.
      ctx.strokeStyle = css(NOW_LINE.rgb, nowAlpha(f.now.light));
      ctx.lineWidth = nowWidth(f.now.light);
      ctx.beginPath();
      ctx.moveTo(f.now.x0, f.now.y);
      ctx.lineTo(f.now.x1, f.now.y);
      ctx.stroke();
      // The gate: two posts and an arch.
      if (f.gate) {
        const gt = f.gate;
        ctx.strokeStyle = css(gt.skipping ? GATE.warn : GATE.rgb, GATE.alpha);
        ctx.lineWidth = GATE.width;
        ctx.beginPath();
        archPath(gt, (x, y, first) => (first ? ctx.moveTo(x, y) : ctx.lineTo(x, y)));
        ctx.stroke();
      }
      // The pulse, last and unbloomed, inside its box.
      if (!o.noPulse && f.pulse.intensity > 0) {
        const p = f.pulse;
        ctx.save();
        ctx.beginPath();
        ctx.rect(p.x, p.y, p.w, p.h);
        ctx.clip();
        ctx.translate(p.x + p.w / 2, p.y + p.h * 0.75);
        ctx.scale(p.w / 2, p.h * 0.75);
        const rg = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
        rg.addColorStop(0, css(PULSE_RGB, 0.55 * p.intensity));
        rg.addColorStop(0.5, css(PULSE_RGB, 0.2 * p.intensity));
        rg.addColorStop(1, css(PULSE_RGB, 0));
        ctx.globalCompositeOperation = "lighter";
        ctx.fillStyle = rg;
        ctx.fillRect(-1, -1, 2, 2);
        ctx.restore();
      }
    },
    destroy() {
      canvas.width = 0;
    },
  };
}

/** The gate's outline: posts up from the ground, joined by a half-ellipse. */
export function archPath(
  g: NonNullable<Frame["gate"]>,
  to: (x: number, y: number, first: boolean) => void,
  steps = 24,
) {
  const cx = (g.x0 + g.x1) / 2;
  const rx = (g.x1 - g.x0) / 2;
  const top = g.y - g.height;
  const ry = Math.min(g.height * 0.35, rx * 0.5);
  to(g.x0, g.y, true);
  to(g.x0, top + ry, false);
  for (let i = 1; i <= steps; i++) {
    const a = Math.PI - (Math.PI * i) / steps;
    to(cx + rx * Math.cos(a), top + ry - ry * Math.sin(a), false);
  }
  to(g.x1, g.y, false);
}

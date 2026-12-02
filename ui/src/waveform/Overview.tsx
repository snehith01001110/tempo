// A whole song at a glance (HU-11): its loudness shape, section names, mix points, the part
// played dimmed, the playhead. Redrawn when the second changes. Moving the pointer over it
// says what is there (bar, section, level); it never seeks: the DJ keeps the timing.

import { useEffect, useMemo, useRef, useState } from "react";
import type { TrackDetailView } from "../api/types.gen.ts";
import { palette } from "./palette.ts";
import s from "./waveform.module.css";

export interface OverviewProps {
  detail: TrackDetailView;
  /** Seconds of the song played so far, or null. */
  position: number | null;
  /** Where the DJ will leave, seconds of the song. */
  exitS?: number | null;
  /** Draw section names below. */
  sections?: boolean;
  height?: string;
}

/** What lies at song time `t`: the bar, the section, the level. */
export function inspect(d: TrackDetailView, t: number) {
  const bar = [...d.bars].reverse().find((b) => b.time_s <= t)?.bar ?? null;
  const section = d.sections.find((x) => t >= x.start_s && t < x.end_s)?.role ?? null;
  const o = d.overview;
  const i = Math.floor(t / (o.hop_s || 0.1));
  const v = o.values[i];
  const lufs = v === undefined ? null : o.floor_lufs + (v / 255) * (o.ceiling_lufs - o.floor_lufs);
  return { bar, section, lufs };
}

export function Overview({
  detail,
  position,
  exitS,
  sections = true,
  height = "48px",
}: OverviewProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [hover, setHover] = useState<{ x: number; t: number } | null>(null);
  const duration = detail.track.duration_s || 1;
  const second = position === null ? -1 : Math.floor(position);
  useEffect(() => {
    const c = ref.current;
    const ctx = c?.getContext("2d");
    if (!c || !ctx) return;
    const colours = palette(c);
    const r = c.getBoundingClientRect();
    const dpr = window.devicePixelRatio || 1;
    c.width = Math.max(1, Math.round(r.width * dpr));
    c.height = Math.max(1, Math.round(r.height * dpr));
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const { width: w, height: h } = r;
    ctx.clearRect(0, 0, w, h);
    const o = detail.overview;
    const hop = o.hop_s || 0.1;
    const played = second < 0 ? 0 : (second / duration) * w;
    for (let x = 0; x < w; x++) {
      const a = Math.floor(((x / w) * duration) / hop);
      const b = Math.max(a + 1, Math.floor((((x + 1) / w) * duration) / hop));
      let m = 0;
      for (let i = a; i < b; i++) m = Math.max(m, o.values[i] ?? 0);
      // The level above 40 LU below the ceiling is drawn; quieter is the floor.
      const level = Math.max(0, (m / 255 - 1 / 3) * 1.5);
      const bar = Math.round(level * (h - 2));
      ctx.fillStyle = colours.marker;
      ctx.globalAlpha = x < played ? 0.35 : 0.9;
      ctx.fillRect(x, h - bar, 1, bar);
    }
    ctx.globalAlpha = 1;
    ctx.fillStyle = colours.bar;
    for (const sec of detail.sections)
      ctx.fillRect(Math.round((sec.start_s / duration) * w), 0, 1, h);
    if (exitS != null) {
      ctx.fillStyle = colours.text;
      const x = Math.round((exitS / duration) * w);
      ctx.beginPath();
      ctx.moveTo(x - 5, 0);
      ctx.lineTo(x + 5, 0);
      ctx.lineTo(x, 7);
      ctx.fill();
      ctx.fillRect(x, 0, 1, h);
    }
    if (second >= 0) {
      ctx.fillStyle = colours.playhead;
      ctx.fillRect(Math.round(played) - 1, 0, 2, h);
    }
  }, [detail, duration, second, exitS]);
  const info = useMemo(() => (hover ? inspect(detail, hover.t) : null), [hover, detail]);
  return (
    <div className={s.overview} style={{ height: sections ? undefined : height }}>
      <canvas
        ref={ref}
        className={s.overviewCanvas}
        style={{ height }}
        role="img"
        aria-label="The whole song"
        onPointerMove={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const x = e.clientX - r.left;
          setHover({ x, t: (x / r.width) * duration });
        }}
        onPointerLeave={() => setHover(null)}
      />
      {hover && info && (
        <span className={s.inspect} style={{ left: hover.x }}>
          {info.bar === null ? "—" : `bar ${info.bar}`} · {info.section ?? "—"} ·{" "}
          {info.lufs === null ? "—" : `${info.lufs.toFixed(1)} LUFS`}
        </span>
      )}
      {sections && (
        <div className={s.sections} aria-hidden="true">
          {detail.sections.map((sec) => (
            <span
              key={sec.start_s}
              className={s.section}
              style={{
                left: `${(sec.start_s / duration) * 100}%`,
                width: `${((sec.end_s - sec.start_s) / duration) * 100}%`,
              }}
            >
              {sec.role}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

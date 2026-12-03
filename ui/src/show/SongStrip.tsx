// The whole song along the bottom of the show (SH-04, `docs/m10/4-show.md` section 2.2): the
// road seen from above, end to end. Across the strip's height lie the same zones as across the
// road (the shoulders at the top and bottom edges, the spine in the middle), each lit by its
// lane's level, in its lane's colour; the part played is dimmed; a playhead; a mark where the DJ
// will leave; the sections' starts. Hovering says what is there (bar, section, time); it never
// seeks. It is the progress bar "Position in the track".

import { useEffect, useRef, useState } from "react";
import type { TrackDetailView } from "../api/types.gen.ts";
import { minutes } from "../design/format.ts";
import { mss } from "../host/kit.tsx";
import { peakOver, secondsPerPoint, type Waveform } from "../waveform/data.ts";
import { inspect } from "../waveform/Overview.tsx";
import { DEFAULT_PALETTE, type Rgb } from "./project.ts";
import { BAND_ZONES, SECTION_WORDS, STEM_ZONES, ZONE_EDGES } from "./scene.ts";
import s from "./show.module.css";

export interface SongStripProps {
  /** The song's detail; without it, a plain bar. */
  detail: TrackDetailView | null;
  /** Length of the song, s. */
  duration: number;
  waveform: Waveform | null;
  /** Song seconds now. */
  position: number;
  /** Where the DJ will leave, song seconds. */
  exit: number | null;
}

/** How much of the played part's light is kept. */
const PLAYED = 0.35;

const css = ([r, g, b]: Rgb, a: number) =>
  `rgba(${Math.round(r * 255)},${Math.round(g * 255)},${Math.round(b * 255)},${a.toFixed(3)})`;

function draw(
  c: HTMLCanvasElement,
  p: Omit<SongStripProps, "position" | "detail"> & { detail: TrackDetailView },
  playedTo: number,
) {
  const ctx = c.getContext("2d");
  if (!ctx) return;
  const r = c.getBoundingClientRect();
  const dpr = window.devicePixelRatio || 1;
  c.width = Math.max(1, Math.round(r.width * dpr));
  c.height = Math.max(1, Math.round(r.height * dpr));
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  const w = r.width;
  const h = r.height;
  ctx.clearRect(0, 0, w, h);
  const duration = p.duration || 1;
  const played = (playedTo / duration) * w;
  const mid = h / 2;
  const wf = p.waveform;
  const stems = wf?.lanes.some((l) => l.kind === "vocals" || l.kind === "drums") ?? false;
  const zones = stems ? STEM_ZONES : BAND_ZONES;
  const lanes = zones.map((k) => wf?.lanes.find((l) => l.kind === k) ?? null);
  const spp = wf ? secondsPerPoint(wf) : 1;
  for (let x = 0; x < w; x++) {
    const s0 = (x / w) * duration;
    const s1 = ((x + 1) / w) * duration;
    const dim = x < played ? PLAYED : 1;
    if (!wf) {
      // No waveform yet: the loudness overview, in the text colour.
      const o = p.detail.overview;
      const hop = o.hop_s || 0.1;
      let m = 0;
      for (let i = Math.floor(s0 / hop); i < Math.max(Math.floor(s0 / hop) + 1, s1 / hop); i++)
        m = Math.max(m, o.values[i] ?? 0);
      const v = m / 255;
      const level = Math.max(0, (v - 1 / 3) * 1.5);
      ctx.fillStyle = `rgba(230,233,240,${(0.15 + 0.6 * level) * dim})`;
      ctx.fillRect(x, mid - (level * h) / 2, 1, level * h);
      continue;
    }
    let inner = 0;
    zones.forEach((kind, k) => {
      const lane = lanes[k];
      const outer = ZONE_EDGES[k] ?? 1;
      const level = lane ? peakOver(lane.data, s0 / spp, s1 / spp) / 255 : 0;
      const a = (0.08 + 0.85 * level) * dim;
      ctx.fillStyle = css(DEFAULT_PALETTE.lanes[kind], a);
      const y0 = (inner * h) / 2;
      const y1 = (outer * h) / 2;
      // Mirrored about the centre line, as the road is.
      ctx.fillRect(x, mid - y1, 1, y1 - y0);
      ctx.fillRect(x, mid + y0, 1, y1 - y0);
      inner = outer;
    });
  }
  ctx.fillStyle = "rgba(230,233,240,0.35)";
  for (const sec of p.detail.sections)
    ctx.fillRect(Math.round((sec.start_s / duration) * w), 0, 1, h);
  if (p.exit !== null) {
    const x = Math.round((p.exit / duration) * w);
    ctx.fillStyle = "rgba(230,233,240,0.95)";
    ctx.beginPath();
    ctx.moveTo(x - 6, 0);
    ctx.lineTo(x + 6, 0);
    ctx.lineTo(x, 8);
    ctx.fill();
    ctx.fillRect(x, 0, 1, h);
  }
}

export function SongStrip(p: SongStripProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [hover, setHover] = useState<{ x: number; t: number } | null>(null);
  const duration = p.duration || 1;
  // The dimmed part is redrawn each second; the playhead moves on its own.
  const second = Math.floor(p.position);
  useEffect(() => {
    const c = ref.current;
    if (!c || !p.detail || typeof c.getContext !== "function") return;
    draw(c, { detail: p.detail, duration, waveform: p.waveform, exit: p.exit }, second);
  }, [p.detail, p.waveform, p.exit, second, duration]);
  const pct = Math.max(0, Math.min(100, (p.position / duration) * 100));
  const info = hover && p.detail ? inspect(p.detail, hover.t) : null;
  return (
    <div
      className={s.strip}
      role="progressbar"
      aria-label="Position in the track"
      aria-valuemin={0}
      aria-valuemax={Math.round(duration)}
      aria-valuenow={Number(p.position.toFixed(1))}
      aria-valuetext={`${minutes(p.position)} of ${minutes(duration)}`}
      onPointerMove={(e) => {
        const r = e.currentTarget.getBoundingClientRect();
        const x = e.clientX - r.left;
        setHover({ x, t: Math.max(0, Math.min(duration, (x / r.width) * duration)) });
      }}
      onPointerLeave={() => setHover(null)}
    >
      <canvas ref={ref} className={s.stripCanvas} />
      <span className={s.playhead} style={{ left: `${pct}%` }} aria-hidden="true" />
      {hover && info && (
        <span className={s.inspect} style={{ left: hover.x }} aria-hidden="true">
          {info.bar === null ? "—" : `bar ${info.bar}`} ·{" "}
          {info.section ? SECTION_WORDS[info.section as keyof typeof SECTION_WORDS] : "—"} ·{" "}
          {mss(hover.t)}
        </span>
      )}
    </div>
  );
}

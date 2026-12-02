// Small line charts in output time (SVG): the mixer's curves, and the predicted level with
// the measured one drawn over it. Fixed axes, units on every scale.

import s from "./display.module.css";

export interface Series {
  label: string;
  points: Array<[number, number]>;
  colour: string;
  dashed?: boolean;
}

export function Curves({
  series,
  from,
  to,
  min,
  max,
  now,
  height = 120,
  unit,
  limit,
}: {
  series: Series[];
  from: number;
  to: number;
  min: number;
  max: number;
  now?: number;
  height?: number;
  unit?: string;
  limit?: { value: number; label: string };
}) {
  const W = 1000;
  const x = (t: number) => ((t - from) / Math.max(1e-6, to - from)) * W;
  const y = (v: number) => height - ((v - min) / Math.max(1e-6, max - min)) * height;
  return (
    <svg
      className={s.curves}
      viewBox={`0 0 ${W} ${height}`}
      preserveAspectRatio="none"
      role="img"
      aria-label={series.map((x) => x.label).join(", ")}
    >
      {limit && (
        <line
          x1={0}
          x2={W}
          y1={y(limit.value)}
          y2={y(limit.value)}
          className={s.limit}
          vectorEffect="non-scaling-stroke"
        />
      )}
      {series.map((ser) => (
        <polyline
          key={ser.label}
          fill="none"
          stroke={ser.colour}
          strokeWidth={2}
          strokeDasharray={ser.dashed ? "6 5" : undefined}
          vectorEffect="non-scaling-stroke"
          points={ser.points
            .filter(([t]) => t >= from - 1 && t <= to + 1)
            .map(([t, v]) => `${x(t).toFixed(1)},${y(Math.max(min, Math.min(max, v))).toFixed(1)}`)
            .join(" ")}
        />
      ))}
      {now !== undefined && now >= from && now <= to && (
        <line
          x1={x(now)}
          x2={x(now)}
          y1={0}
          y2={height}
          className={s.nowLine}
          vectorEffect="non-scaling-stroke"
        />
      )}
      {unit && (
        <text x={4} y={14} className={s.axis}>
          {max} {unit}
        </text>
      )}
    </svg>
  );
}

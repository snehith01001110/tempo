// The host UI's own pieces (ADR 0030): a readout that rolls to its new value, a score split
// into its named parts, key hints. One encoding everywhere: tabular digits, a fixed precision
// per quantity, a unit, and "—" for what is not known (never 0).

import { useEffect, useRef, useState } from "react";
import type { CostParts } from "../api/types.gen.ts";
import s from "./host.module.css";

const reduced = () =>
  typeof window !== "undefined" &&
  typeof window.matchMedia === "function" &&
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** A number that moves to its new value over `ms` instead of jumping (not with reduced motion). */
export function useRolling(value: number | null, ms = 240): number | null {
  const [shown, setShown] = useState(value);
  const from = useRef(value);
  useEffect(() => {
    if (
      value === null ||
      from.current === null ||
      reduced() ||
      typeof requestAnimationFrame !== "function"
    ) {
      from.current = value;
      setShown(value);
      return;
    }
    const start = performance.now();
    const a = from.current;
    let frame = 0;
    const step = () => {
      const k = Math.min(1, (performance.now() - start) / ms);
      const eased = 1 - (1 - k) ** 3;
      setShown(a + (value - a) * eased);
      if (k < 1) frame = requestAnimationFrame(step);
      else from.current = value;
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [value, ms]);
  return shown;
}

/** Formats a number to `digits` places, or "—". */
export const fixed = (v: number | null | undefined, digits: number) =>
  v === null || v === undefined || !Number.isFinite(v) ? "—" : v.toFixed(digits);

/** m:ss, or "—". */
export function mss(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) return "—";
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** A signed percentage with one decimal: "+1.6 %". What rounds to zero is "+0.0 %", never
 * "−0.0 %". */
export const signedPct = (v: number | null | undefined) => {
  if (v === null || v === undefined || !Number.isFinite(v)) return "—";
  const r = Math.abs(v).toFixed(1);
  return `${v >= 0 || Number(r) === 0 ? "+" : "−"}${r} %`;
};

export function Readout({
  label,
  value,
  unit,
  size = "md",
  align = "start",
}: {
  label: string;
  value: string;
  unit?: string;
  size?: "sm" | "md" | "lg" | "big";
  align?: "start" | "end";
}) {
  return (
    <div className={`${s.readout} ${s[`readout-${size}`] ?? ""}`} style={{ textAlign: align }}>
      <span className={s.readoutLabel}>{label}</span>
      <span className={s.readoutValue}>
        {value}
        {unit && value !== "—" && <span className={s.readoutUnit}> {unit}</span>}
      </span>
    </div>
  );
}

/** What each cost part is called on screen. */
export const PART_LABELS: Record<keyof CostParts, string> = {
  technique: "technique",
  key: "key",
  moment: "moment",
  overlap: "overlap",
  level: "level",
  predicted_hole: "dip",
  predicted_jump: "jump",
  predicted_gates: "gate",
  tempo: "tempo",
  energy: "energy",
  variety: "variety",
  link: "link",
};

/** The parts, in a fixed order, that make up a score. */
export const PART_ORDER: (keyof CostParts)[] = [
  "tempo",
  "key",
  "energy",
  "level",
  "moment",
  "technique",
  "overlap",
  "predicted_hole",
  "predicted_jump",
  "predicted_gates",
];

/** A score split into its named parts, on a common scale `max`. Lower is better. */
export function PartsBar({ parts, max }: { parts: CostParts; max: number }) {
  const total = PART_ORDER.reduce((a, k) => a + Math.max(0, parts[k] ?? 0), 0);
  const shown = PART_ORDER.filter((k) => (parts[k] ?? 0) > 0.001);
  return (
    <div className={s.parts}>
      <div
        className={s.partsTrack}
        role="img"
        aria-label={`score ${total.toFixed(2)}: ${shown.map((k) => `${PART_LABELS[k]} ${parts[k].toFixed(2)}`).join(", ")}`}
      >
        {shown.map((k, i) => (
          <span
            key={k}
            className={s.partsSegment}
            style={{
              width: `${(parts[k] / Math.max(max, 1e-6)) * 100}%`,
              opacity: 0.95 - (i % 4) * 0.18,
            }}
            title={`${PART_LABELS[k]} ${parts[k].toFixed(2)}`}
          />
        ))}
      </div>
      <div className={s.partsLegend} aria-hidden="true">
        {shown.slice(0, 4).map((k) => (
          <span key={k}>
            {PART_LABELS[k]} {parts[k].toFixed(2)}
          </span>
        ))}
      </div>
    </div>
  );
}

/** A key that does the thing, shown on a control. */
export function KeyHint({ k }: { k: string }) {
  return <kbd className={s.key}>{k}</kbd>;
}

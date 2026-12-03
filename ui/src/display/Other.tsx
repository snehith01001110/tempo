// The display's quiet scenes: Settle (the result line after a mix), Idle, Analysing,
// Stopped, and the veil for a lost connection. The display never shows a control, a rating
// or an error other than a lost connection (plan section 4.3).

import type { MeasuredView, TemplateKind } from "../api/types.gen.ts";
import { fixed } from "../host/kit.tsx";
import { PRODUCT_NAME } from "../product.ts";
import s from "./display.module.css";
import { technique } from "./words.ts";

export function SettleLine({
  template,
  seconds,
  measured,
}: {
  template: TemplateKind;
  seconds: number;
  measured: MeasuredView | null;
}) {
  return (
    <div className={s.result} role="status">
      <span>
        {technique(template)} · {fixed(seconds, 0)} s
      </span>
      {measured && (
        <>
          <span className={measured.hole_lu <= 3 ? s.pass : s.miss}>
            dip {fixed(measured.hole_lu, 1)} LU {measured.hole_lu <= 3 ? "pass" : "miss"}
          </span>
          {measured.beat_median_ms !== null && (
            <span className={measured.beat_median_ms <= 12 ? s.pass : s.miss}>
              beats {fixed(measured.beat_median_ms, 0)} ms{" "}
              {measured.beat_median_ms <= 12 ? "pass" : "miss"}
            </span>
          )}
        </>
      )}
    </div>
  );
}

export function Idle() {
  return (
    <div className={s.safe} style={{ gridTemplateRows: "1fr" }}>
      <div className={s.center}>
        <span className={s.brand}>{PRODUCT_NAME}</span>
        <span className={s.state}>Choose music on the control screen</span>
      </div>
    </div>
  );
}

export function Analysing({ left }: { left: number | null }) {
  return (
    <div className={s.safe} style={{ gridTemplateRows: "1fr" }}>
      <div className={s.center}>
        <span className={s.state}>Getting the music ready</span>
        <span className={s.brand}>{left === null ? "…" : left}</span>
        <span className={s.note}>{left === null ? "" : "songs left to analyse"}</span>
      </div>
    </div>
  );
}

export function Stopped() {
  return (
    <div className={s.safe} style={{ gridTemplateRows: "1fr" }}>
      <div className={s.center}>
        <span className={s.brand}>{PRODUCT_NAME}</span>
        <span className={s.state}>Stopped</span>
      </div>
    </div>
  );
}

export function LostVeil() {
  return (
    <div className={s.veil} role="alert">
      Connection to the engine lost
    </div>
  );
}

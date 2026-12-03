// The views over the show (SH-08, `docs/m10/4-show.md` section 2.5 and the SH-08 ticket):
// Library, Set log and Health open as sheets over the dimmed show, which keeps running behind
// them. A sheet is one panel in the panels' style (dark, translucent, blurred, a hairline
// border, 12 px radius); the groups inside it are flat (no card inside a card). The route
// names the sheet (`#/library`, `#/log`, `#/health`), so a link, a key and the browser's Back
// all open and close it. Escape, Close or a click on the dimmed show closes it.

import { useEffect, useId, useRef } from "react";
import { useClock } from "../api/hooks.tsx";
import { clock } from "../design/format.ts";
import { Button } from "../design/primitives.tsx";
import { KeyHint } from "../host/kit.tsx";
import { Health } from "../screens/health/Health.tsx";
import { Library } from "../screens/library/Library.tsx";
import { SetLog } from "../screens/log/SetLog.tsx";
import s from "./show.module.css";

export type SheetKind = "library" | "log" | "health";

export const SHEET_TITLES: Record<SheetKind, string> = {
  library: "Library",
  log: "Set log",
  health: "Health",
};

/** The sheet a route names, or null for the show alone. */
export function sheetOf(route: string): SheetKind | null {
  return route === "library" || route === "log" || route === "health" ? route : null;
}

/** Back to the show alone. */
export function closeSheet() {
  window.location.hash = "#/";
}

function SetClock() {
  const { now_s } = useClock();
  return (
    <span
      className={s.sheetClock}
      role="timer"
      aria-label="Set time"
      title="Time since the set started"
    >
      {clock(now_s)}
    </span>
  );
}

export function Sheet({ kind, onClose = closeSheet }: { kind: SheetKind; onClose?: () => void }) {
  const title = useId();
  const box = useRef<HTMLDivElement>(null);
  // The focus goes into the sheet when it opens and back where it was when it closes.
  useEffect(() => {
    const back = document.activeElement as HTMLElement | null;
    box.current?.focus();
    return () => {
      if (back && back !== document.body && document.contains(back)) back.focus?.();
    };
  }, []);
  return (
    <>
      {/* The dimmed show: a click on it goes back to the show. */}
      <div className={s.scrim} aria-hidden="true" onClick={onClose} />
      <div
        ref={box}
        className={s.viewSheet}
        role="dialog"
        aria-labelledby={title}
        tabIndex={-1}
        data-sheet={kind}
      >
        <header className={s.viewSheetHead}>
          <h2 id={title} className={s.viewSheetTitle}>
            {SHEET_TITLES[kind]}
          </h2>
          {kind === "log" && <SetClock />}
          <Button onClick={onClose} title="Back to the show">
            Close <KeyHint k="Esc" />
          </Button>
        </header>
        <div className={s.viewSheetBody}>
          {kind === "library" && <Library />}
          {kind === "log" && <SetLog />}
          {kind === "health" && <Health />}
        </div>
      </div>
    </>
  );
}

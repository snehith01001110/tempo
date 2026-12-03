// The show's still states (SH-04, `docs/m10/4-show.md` section 2.8): nothing chosen (the dark
// plain, the product's name, choose a folder), analysing (one line that counts), stopped (the
// last picture, dimmed, with Resume), a folder that failed, a set starting. A view of props:
// the console passes its buttons, the room display passes none.

import type { ReactNode } from "react";
import { folderName, startLine } from "../app/music.tsx";
import { PRODUCT_NAME } from "../product.ts";
import s from "./show.module.css";

export type StillKind = "empty" | "analysing" | "ready" | "failed" | "stopped";

export interface StillProps {
  kind: StillKind;
  folder: string | null;
  /** Songs left to analyse, once known. */
  pending: number | null;
  /** Songs still to analyse before the set starts, once known (PF-03). */
  startsAfter?: number | null;
  /** About how many seconds until the set starts, once it can be estimated. */
  startsInS?: number | null;
  /** Why a folder failed. */
  message: string | null;
  /** The console's buttons (none on the room display). */
  actions?: ReactNode;
}

export function Still({
  kind,
  folder,
  pending,
  startsAfter = null,
  startsInS = null,
  message,
  actions,
}: StillProps) {
  const name = folderName(folder);
  return (
    <div className={s.still} data-still={kind}>
      {kind === "empty" && (
        <>
          <span className={s.brand} aria-hidden="true">
            {PRODUCT_NAME}
          </span>
          <h3 className={s.stillTitle}>No music yet</h3>
          <p className={s.stillLine}>
            Choose a folder of music on this Mac. {PRODUCT_NAME} analyses it once, then mixes it
            into a set.
          </p>
        </>
      )}
      {kind === "analysing" && (
        <>
          <h3 className={s.stillTitle}>Getting {name} ready</h3>
          <p className={s.stillLine}>
            Analysing the songs: tempo, beats, key and sections. {startLine(startsAfter, startsInS)}
          </p>
          {pending !== null && (
            <p className={s.stillLine}>
              {pending} {pending === 1 ? "song" : "songs"} to analyse in all; the rest join the set
              while it plays.
            </p>
          )}
        </>
      )}
      {kind === "ready" && <p className={s.stillLine}>Starting the set…</p>}
      {kind === "failed" && (
        <>
          <h3 className={s.stillTitle}>{name} could not be played</h3>
          <p className={s.stillLine}>{message}</p>
        </>
      )}
      {kind === "stopped" && (
        <>
          <h3 className={s.stillTitle}>Stopped</h3>
          <p className={s.stillLine}>
            {name} is saved where it stopped. The engine is still running; nothing is playing.
          </p>
        </>
      )}
      {actions && <div className={s.stillActions}>{actions}</div>}
    </div>
  );
}

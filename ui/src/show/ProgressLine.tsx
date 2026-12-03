// The bar along the bottom of the show (owner request, ADR 0031): where we are in this song,
// and when the mix into the next one begins. A thin line, the part played lit; the time played
// at its left and the time left at its right, in tabular digits; one marker where the mix
// starts, labelled with the song it goes to and the song time it starts at. Nothing else.
// It is the progress bar "Position in the track". A pure view of its props.

import { minutes } from "../design/format.ts";
import { mss } from "../host/kit.tsx";
import s from "./show.module.css";

export interface ProgressLineProps {
  /** Song seconds now. */
  position: number;
  /** Length of the song, s. */
  duration: number;
  /** Where the mix into the next song starts, song seconds; null when none is planned. */
  exit: number | null;
  /** The next song's title, for the marker; null when not known. */
  nextTitle: string | null;
  /** The next mix is a skip. */
  skipping?: boolean;
}

const pct = (x: number, of: number) => Math.max(0, Math.min(100, (x / (of || 1)) * 100));

export function ProgressLine({ position, duration, exit, nextTitle, skipping }: ProgressLineProps) {
  const at = pct(position, duration);
  const mark = exit === null || exit < position ? null : pct(exit, duration);
  const label =
    mark === null
      ? null
      : `${skipping ? "Skip → " : "→ "}${nextTitle ?? "next song"} · ${mss(exit)}`;
  return (
    <div className={s.progress}>
      <span className={s.progressTime}>{mss(position)}</span>
      <div
        className={s.progressLine}
        role="progressbar"
        aria-label="Position in the track"
        aria-valuemin={0}
        aria-valuemax={Math.round(duration)}
        aria-valuenow={Number(position.toFixed(1))}
        aria-valuetext={`${minutes(position)} of ${minutes(duration)}${
          label === null ? "" : `; the mix ${label.replace(/^(Skip )?→ /, "into ")}`
        }`}
      >
        <span className={s.progressPlayed} style={{ width: `${at}%` }} />
        <span className={s.progressHead} style={{ left: `${at}%` }} aria-hidden="true" />
        {mark !== null && (
          <>
            <span className={s.mixMark} style={{ left: `${mark}%` }} aria-hidden="true" />
            <span
              className={s.mixLabel}
              data-side={mark > 50 ? "left" : "right"}
              style={{ left: `${mark}%` }}
              aria-hidden="true"
            >
              {label}
            </span>
          </>
        )}
      </div>
      <span className={s.progressTime}>−{mss(Math.max(0, duration - position))}</span>
    </div>
  );
}

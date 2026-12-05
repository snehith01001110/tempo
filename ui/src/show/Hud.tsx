// The words over the show (SH-04, `docs/m10/4-show.md` section 2.2): top left the song (its
// artwork, title, artist and a row of facts), top right the countdown to the next mix in time
// and in bars, along the bottom one thin line: where we are in the song and where the mix into
// the next one starts (owner request, ADR 0031). A pure view of `HudModel`. The region is
// "Now playing", its level-3 heading the title, as the console's tests know them.

import type { ReactNode } from "react";
import { Artwork } from "../design/Artwork.tsx";
import { fixed, mss } from "../host/kit.tsx";
import { type HudModel, spokenCountdown, titleOf } from "./hud.ts";
import { ProgressLine } from "./ProgressLine.tsx";
import s from "./show.module.css";

export interface HudProps {
  model: HudModel;
  /** Anything else that belongs to "Now playing" (the console's still states). */
  children?: ReactNode;
  /** The console's larger title block (owner request): a bigger cover and title. */
  large?: boolean;
}

export function Hud({ model: m, children, large = false }: HudProps) {
  const bars = m.next.bars;
  return (
    <section className={s.hud} aria-label="Now playing">
      {m.track && (
        <div className={s.song} data-large={large}>
          {/* The tile is neutral: in the show no colour stands for a key (section 1). */}
          <Artwork id={m.track.id} art={m.art} size={large ? "96px" : "64px"} />
          <div className={s.songText}>
            <h3 className={s.title} title={titleOf(m.track)}>
              {titleOf(m.track)}
            </h3>
            {m.track.artist && <p className={s.artist}>{m.track.artist}</p>}
            <p className={s.facts}>
              <span>{fixed(m.bpm, 1)} BPM</span>
              <span>{m.key ?? "—"}</span>
              {m.stems && <span>stems</span>}
            </p>
          </div>
        </div>
      )}
      {m.track && (
        <div className={s.countdown} data-skipping={m.next.skipping}>
          <span className={s.countLabel}>{m.next.skipping ? "Skipping" : "Next mix"}</span>
          <span className={s.countValue} role="timer" aria-label="Next mix in">
            {/* Whole seconds rounded up, as the gate and the skip caption count. */}
            {m.next.inS === null ? "—" : mss(Math.ceil(m.next.inS))}
          </span>
          <span className={s.countBars}>
            {bars === null ? " " : `in ${bars} ${bars === 1 ? "bar" : "bars"}`}
          </span>
          {/* The timer is silent; this speaks at 30 s and 10 s only (SH-11). */}
          <span className="visually-hidden" aria-live="polite" aria-atomic="true">
            {spokenCountdown(m.next, m.nextTitle)}
          </span>
        </div>
      )}
      {m.strip && (
        <div className={s.stripBox}>
          <ProgressLine
            position={m.strip.position}
            duration={m.strip.duration}
            exit={m.next.inS === null ? null : m.strip.exit}
            nextTitle={m.nextTitle}
            skipping={m.next.skipping}
          />
        </div>
      )}
      {children}
    </section>
  );
}

// The moments as words over the show (SH-05, `docs/m10/4-show.md` section 2.4): the candidate
// tiles at the horizon right of the road, one caption at the top centre, the result chip above
// the song strip. A view of `Moments`, which is a pure function of time: with Reduce Motion
// the tiles do not move (they appear and go), and nothing else here moves anyway.

import { useId } from "react";
import { Artwork } from "../design/Artwork.tsx";
import { fixed } from "../host/kit.tsx";
import type { Moments } from "./moments.ts";
import s from "./show.module.css";

export interface MomentsViewProps {
  m: Moments;
  reduceMotion: boolean;
  /** Extra text for the mixing caption (the console's "… is out in 12 s"). */
  mixingTail?: string;
}

export function Tiles({ m, reduceMotion }: { m: Moments; reduceMotion: boolean }) {
  const t = m.tiles;
  if (!t) return null;
  return (
    <div className={s.tiles} data-phase={t.phase} aria-hidden="true">
      {t.tiles.map((tile, k) => {
        // Rising: all come up from below the horizon; choosing: the others sink; staying: the
        // chosen one alone. Position and opacity follow the moment's own progress.
        const rise = t.phase === "rise" ? t.progress : 1;
        const sink = tile.chosen
          ? 0
          : t.phase === "choose"
            ? t.progress
            : t.phase === "stay"
              ? 1
              : 0;
        const y = reduceMotion ? 0 : (1 - rise) * 24 + sink * 24;
        const opacity = reduceMotion
          ? tile.chosen || t.phase === "rise"
            ? 1
            : 0
          : rise * (1 - sink);
        if (opacity <= 0.01) return null;
        return (
          <div
            key={tile.track}
            className={s.tile}
            data-chosen={tile.chosen}
            style={{ transform: `translateY(${y.toFixed(1)}px)`, opacity, order: k }}
          >
            <Artwork id={tile.track} art={false} size="40px" />
            <span className={s.tileText}>
              <span className={s.tileTitle}>{tile.title}</span>
              <span className={s.tileFacts}>
                {fixed(tile.bpm, 1)} BPM · {tile.key ?? "—"}
              </span>
            </span>
          </div>
        );
      })}
      {t.note && <span className={s.tileNote}>{t.note}</span>}
    </div>
  );
}

export function Caption({
  m,
  mixingTail,
  onOpen,
}: {
  m: Moments;
  mixingTail?: string;
  /** A click opens the inspector (the console's; the display has none). */
  onOpen?: () => void;
}) {
  const wordsId = useId();
  const c = m.caption;
  if (!c) return null;
  const mixing = c.kind === "mixing" ? m.mixing : null;
  const words = <CaptionWords c={c} mixing={mixing} {...(mixingTail ? { mixingTail } : {})} />;
  return (
    <section
      className={s.caption}
      data-caption={c.kind}
      aria-label={
        c.kind === "mixing"
          ? "Transition"
          : c.kind === "link"
            ? "What links the songs"
            : "What the DJ is doing"
      }
    >
      {onOpen ? (
        // Named for what it does; the words stay its description (and the region's text). The
        // button lies over the words rather than holding them, so its name need not contain
        // them (WCAG 2.5.3, label in name) and "Skipping · …" never answers to "Skip".
        <>
          <span id={wordsId}>{words}</span>
          <button
            type="button"
            className={s.captionButton}
            aria-label="Open the inspector"
            aria-describedby={wordsId}
            aria-keyshortcuts="I"
            onClick={onOpen}
          />
        </>
      ) : (
        words
      )}
    </section>
  );
}

function CaptionWords({
  c,
  mixing,
  mixingTail,
}: {
  c: NonNullable<Moments["caption"]>;
  mixing: Moments["mixing"];
  mixingTail?: string;
}) {
  return (
    <>
      {mixing ? (
        <>
          {mixing.voice ? (
            // A mashup (SH-10): whose voice, whose music.
            <>
              <span>Voice of {mixing.voice.voice}</span>
              <span aria-hidden="true"> · </span>
              <span>music of {mixing.voice.music}</span>
            </>
          ) : (
            <>
              <span>Mixing</span>
              <span aria-hidden="true"> · </span>
              <span>{mixing.technique}</span>
            </>
          )}
          <span aria-hidden="true"> · </span>
          <span>
            bar {mixing.bar} of {mixing.of}
          </span>
        </>
      ) : (
        <span>{c.text}</span>
      )}
      {mixing && (
        <span className={s.captionTitles}>
          <span>{mixing.from}</span>
          <span aria-hidden="true"> → </span>
          <span className="visually-hidden"> into </span>
          {/* The incoming title grows with its share of the mix. */}
          <span style={{ fontSize: `${(18 + 8 * mixing.share).toFixed(1)}px` }}>{mixing.to}</span>
        </span>
      )}
      {mixing && mixingTail && <span className={s.captionTail}>{mixingTail}</span>}
    </>
  );
}

export function ResultChip({ m, onOpen }: { m: Moments; onOpen?: (id: string) => void }) {
  const c = m.chip;
  if (!c) return null;
  const body = (
    <>
      <span>{c.label}</span>
      {c.checks.map((x) => (
        <span key={x.text} className={x.pass ? s.pass : s.miss}>
          {x.text} {x.pass ? "pass" : "miss"}
        </span>
      ))}
    </>
  );
  return onOpen ? (
    <button type="button" className={s.chip} data-chip={c.id} onClick={() => onOpen(c.id)}>
      {body}
    </button>
  ) : (
    <div className={s.chip} data-chip={c.id} role="status">
      {body}
    </div>
  );
}

// The console's Now screen beside the landscape (owner requests, ADR 0031): the next song in a
// card that stays, where the planner's choice is revealed when it is made; and, around each
// transition, the mixer's moves with a playhead at the output time. Pure views of their props.

import type { CSSProperties } from "react";
import type { TransitionDetailView } from "../api/types.gen.ts";
import { Artwork } from "../design/Artwork.tsx";
import { MoveCurves } from "../display/Reveal.tsx";
import { techniqueHow, techniqueName } from "../display/techniques.ts";
import { mss } from "../host/kit.tsx";
import type { Tiles } from "./moments.ts";
import s from "./show.module.css";
import { loopWords, type UpNext, untilMix } from "./upnext.ts";

const titleOf = (t: { name: string; title: string | null }) => t.title?.trim() || t.name;

/** The planner's choice as it is made: the songs it weighed with their costs, then the one. */
function Choice({ tiles, reduceMotion }: { tiles: Tiles; reduceMotion: boolean }) {
  const chosen = tiles.tiles.find((x) => x.chosen);
  const max = Math.max(...tiles.tiles.map((x) => x.cost ?? 0), 0.01);
  const grow = reduceMotion || tiles.phase !== "rise" ? 1 : tiles.progress;
  return (
    <>
      <p className={s.upLabel}>
        Considered {tiles.considered} {tiles.considered === 1 ? "song" : "songs"}
        {chosen ? ` · chose ${chosen.title}` : ""}
      </p>
      <ol className={s.choice}>
        {tiles.tiles.map((x) => {
          const fade =
            x.chosen || tiles.phase === "rise"
              ? 1
              : reduceMotion
                ? 0.35
                : 1 - 0.65 * tiles.progress;
          const style: CSSProperties = { opacity: fade };
          return (
            <li
              key={x.track}
              className={s.choiceRow}
              data-chosen={x.chosen && tiles.phase === "choose"}
              style={style}
            >
              <span className={s.choiceTitle} title={x.title}>
                {x.title}
              </span>
              <span className={s.choiceCost} title="Cost: lower is better">
                {x.cost === null ? "—" : x.cost.toFixed(2)}
              </span>
              <span className={s.choiceBar} aria-hidden="true">
                <span style={{ width: `${(((x.cost ?? 0) / max) * 100 * grow).toFixed(1)}%` }} />
              </span>
            </li>
          );
        })}
      </ol>
      <p className={s.upNote}>Cost: lower is better{tiles.note ? ` · ${tiles.note}` : ""}</p>
    </>
  );
}

export interface UpNextCardProps {
  n: UpNext;
  /** Output time, s. */
  t: number;
  /** The planner's choice being revealed (the moments' tiles), or null. */
  tiles: Tiles | null;
  reduceMotion: boolean;
}

/** The next song, always in view while the controls rest (their Next panel takes its place). */
export function UpNextCard({ n, t, tiles, reduceMotion }: UpNextCardProps) {
  const left = untilMix(n, t);
  const revealing = tiles !== null && tiles.phase !== "stay";
  return (
    <section className={s.upNext} aria-label="Up next" data-revealing={revealing}>
      {revealing ? (
        <Choice tiles={tiles} reduceMotion={reduceMotion} />
      ) : (
        <>
          <p className={s.upLabel} data-skipping={n.skipping}>
            {n.skipping ? "Skipping to" : "Up next"}
            <span className={s.upIn}>{left === null ? "now" : `in ${mss(left)}`}</span>
          </p>
          <div className={s.upSong}>
            <Artwork id={n.track.id} art={n.art} size="56px" />
            <div className={s.upText}>
              <strong className={s.upTitle} title={titleOf(n.track)}>
                {titleOf(n.track)}
              </strong>
              {n.track.artist && <span className={s.upArtist}>{n.track.artist}</span>}
              <span className={s.upTech}>
                {techniqueName({ template: n.template, params: n.params ?? null })}
              </span>
            </div>
          </div>
        </>
      )}
    </section>
  );
}

export interface MixPanelProps {
  d: TransitionDetailView;
  /** Output time, s: the playhead. */
  t: number;
  opacity: number;
  /** A song's title by its id. */
  name: (id: string) => string;
}

/** The transition as it happens: who goes to whom, how, and the mixer's moves with now. */
export function MixPanel({ d, t, opacity, name }: MixPanelProps) {
  const state = t < d.start_s ? "coming" : t <= d.end_s ? "mixing" : "done";
  // Loops and jumps (EN-01), in words: which song repeats, and which pass is playing.
  const loops = loopWords(d, t);
  // What the planner chose, in words, with the panel's A and B (SH-10).
  const how = techniqueHow(d.spec, { a: "A", b: "B" });
  return (
    <section className={s.mixPanel} aria-label="The mix" style={{ opacity }}>
      <p className={s.mixHead}>
        <span className={s.mixState}>
          {state === "coming"
            ? `In ${Math.ceil(d.start_s - t)} s`
            : state === "mixing"
              ? "Mixing"
              : "Mixed"}
        </span>
        <span className={s.mixNames}>
          <span title={name(d.from)}>
            <b>A</b> {name(d.from)}
          </span>
          <span title={name(d.to)}>
            → <b>B</b> {name(d.to)}
          </span>
        </span>
        <span className={s.mixTech}>{techniqueName(d.spec)}</span>
      </p>
      {how && <p className={s.mixLoops}>{how}</p>}
      {loops && <p className={s.mixLoops}>{loops}</p>}
      <div className={s.mixCurves}>
        <MoveCurves d={d} now={t} />
      </div>
    </section>
  );
}

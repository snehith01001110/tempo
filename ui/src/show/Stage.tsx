// The show on one screen (SH-04): the canvas, and the words over it. Used by the console's main
// route, the room display (`#/display`, with no controls) and the frozen frames. The canvas
// draws every frame from the clock; the words are worked out ten times a second (or once, for
// a frozen frame) from the same input.

import { type ReactNode, useEffect, useRef, useState } from "react";
import type { TransitionDetailView } from "../api/types.gen.ts";
import type { RendererKind } from "./governor.ts";
import { Hud } from "./Hud.tsx";
import { type HudFacts, type HudModel, hudOf } from "./hud.ts";
import { Caption, ResultChip, Tiles } from "./MomentsView.tsx";
import type { Moments } from "./moments.ts";
import { MixPanel, UpNextCard } from "./Panels.tsx";
import { ShowCanvas } from "./ShowCanvas.tsx";
import { glance, type SceneInput } from "./scene.ts";
import s from "./show.module.css";
import { mixAt, type UpNext, untilMix } from "./upnext.ts";

/** How often the words are worked out while the show runs, ms. */
const WORDS_MS = 100;

export interface StageProps {
  input: (t: number) => SceneInput;
  clock: () => number;
  hold?: boolean;
  /** The next transition's start, and whether it is a pending skip. */
  next: HudFacts["next"];
  /** The playing song from the status, named until the scene knows it (read each time). */
  fallback?: () => HudFacts["fallback"];
  renderer?: RendererKind | "auto";
  level?: number;
  noPulse?: boolean;
  xruns?: () => number | null;
  /** The picture dimmed: stopped, or the connection lost. */
  dimmed?: boolean;
  /** The words over the show (title, countdown, strip); off under a still state. */
  words?: boolean;
  /** Inside the "Now playing" region (still states). */
  hudChildren?: ReactNode;
  /** The DJ's choices as moments (SH-05), at a heard time. */
  moments?: (t: number) => Moments;
  /** More words for the mixing caption at a heard time (the console's "… is out in 12 s"). */
  mixingTail?: (t: number) => string;
  /** A click on the result chip (the console opens the inspector; the display has none). */
  onChip?: (id: string) => void;
  /** A click on the gate or the caption (the console opens the inspector on the next). */
  onInspect?: () => void;
  /** The inspector is open: the controls move to its left. */
  inspecting?: boolean;
  reduceMotion?: boolean;
  /** Bottom left, above the song strip, under the result chip (the console's rate card). */
  bottomLeft?: ReactNode;
  /** The console's top bar sits above the words: they move down to leave it room. */
  bar?: boolean;
  /** Leave the candidate tiles out (the console's Next panel shows the same songs). */
  noTiles?: boolean;
  /** The next song at an output time, for the card that stays (the console's, owner request). */
  upNext?: (t: number) => UpNext | null;
  /** The card steps aside (the controls' Next panel, or the inspector, shows it). */
  upNextHidden?: boolean;
  /** The transitions whose moves the mix panel can show (the console's, owner request). */
  mix?: (t: number) => (TransitionDetailView | null)[];
  /** Over the show (controls). */
  children?: ReactNode;
}

/** What the console's panels show at a time, worked out with the words. */
interface PanelsShown {
  t: number;
  upNext: UpNext | null;
  mix: { d: TransitionDetailView; opacity: number } | null;
  names: Map<string, string>;
}

/** The moments as shown, as a string: progress in twentieths. */
const momentsKey = (m: Moments | null, tail: string) =>
  m
    ? JSON.stringify([
        m.tiles && [
          m.tiles.phase,
          Math.round(m.tiles.progress * 20),
          m.tiles.tiles.length,
          m.tiles.note,
        ],
        m.caption,
        m.mixing && [m.mixing.bar, Math.round(m.mixing.share * 20)],
        m.chip,
        tail,
      ])
    : "";

/** What the words show, as a string: they are set again only when it changes. */
const keyOf = (m: HudModel) =>
  [
    m.track?.id,
    m.track?.title,
    m.art,
    m.bpm?.toFixed(1),
    m.key,
    m.leftS === null ? "" : Math.floor(m.leftS),
    m.next.inS === null ? "" : Math.ceil(m.next.inS),
    m.next.bars,
    m.next.skipping,
    m.strip?.position.toFixed(1),
    m.strip?.duration,
    m.strip?.exit,
    m.nextTitle,
  ].join("|");

export function Stage(p: StageProps) {
  const props = useRef(p);
  props.current = p;
  const [words, setWords] = useState<HudModel | null>(null);
  const [shown2, setMoments] = useState<{ m: Moments; tail: string } | null>(null);
  const momentsShown = useRef("");
  const shown = useRef("");
  const [panels, setPanels] = useState<PanelsShown | null>(null);
  const panelsShown = useRef("");
  // biome-ignore lint/correctness/useExhaustiveDependencies: new inputs are worked out at once
  useEffect(() => {
    const work = () => {
      const pr = props.current;
      const t = pr.clock();
      const input = pr.input(t);
      const m = hudOf(glance(input), input.visuals, {
        t,
        next: pr.next,
        fallback: pr.fallback?.() ?? null,
      });
      const k = keyOf(m);
      if (k !== shown.current) {
        shown.current = k;
        setWords(m);
      }
      const mo = pr.moments?.(t) ?? null;
      const tail = mo?.mixing ? (pr.mixingTail?.(t) ?? "") : "";
      const mk = momentsKey(mo, tail);
      if (mk !== momentsShown.current) {
        momentsShown.current = mk;
        setMoments(mo ? { m: mo, tail } : null);
      }
      // The console's panels: the next song's card and, around a transition, its moves. The
      // mix panel's playhead moves in tenths of a second.
      if (pr.upNext || pr.mix) {
        const un = pr.upNext?.(t) ?? null;
        const mx = pr.mix ? mixAt(t, pr.mix(t)) : null;
        const pk = [
          un && [un.track.id, un.track.title, un.art, un.template, un.skipping, untilMix(un, t)],
          mx && [mx.d.id, mx.d.recipe, t.toFixed(1), mx.opacity.toFixed(2)],
        ];
        const key = JSON.stringify(pk);
        if (key !== panelsShown.current) {
          panelsShown.current = key;
          const names = new Map<string, string>();
          for (const [id, d] of input.visuals.details)
            names.set(id, d.track.title?.trim() || d.track.name);
          setPanels(un || mx ? { t, upNext: un, mix: mx, names } : null);
        }
      }
    };
    work();
    if (p.hold) return;
    const timer = setInterval(work, WORDS_MS);
    return () => clearInterval(timer);
  }, [p.hold, p.input, p.next, p.fallback]);
  return (
    <div
      className={s.stage}
      data-dimmed={p.dimmed ?? false}
      data-bar={p.bar ?? false}
      data-inspecting={p.inspecting ? "true" : "false"}
    >
      <ShowCanvas
        input={p.input}
        clock={p.clock}
        {...(p.onInspect ? { onGate: p.onInspect } : {})}
        {...(p.hold === undefined ? {} : { hold: p.hold })}
        {...(p.renderer === undefined ? {} : { renderer: p.renderer })}
        {...(p.level === undefined ? {} : { level: p.level })}
        {...(p.noPulse === undefined ? {} : { noPulse: p.noPulse })}
        {...(p.xruns === undefined ? {} : { xruns: p.xruns })}
      />
      {words && p.words !== false && (
        <Hud model={words} large={p.bar ?? false}>
          {p.hudChildren}
        </Hud>
      )}
      {panels?.upNext && p.words !== false && (
        <div className={`${s.upNextBox} ${s.fade}`} data-shown={!p.upNextHidden}>
          {/* While the controls' Next panel shows the same song, the card is not drawn. */}
          {!p.upNextHidden && (
            <UpNextCard
              n={panels.upNext}
              t={panels.t}
              tiles={shown2?.m.tiles ?? null}
              reduceMotion={p.reduceMotion ?? false}
            />
          )}
        </div>
      )}
      {panels?.mix && p.words !== false && (
        <MixPanel
          d={panels.mix.d}
          t={panels.t}
          opacity={panels.mix.opacity}
          name={(id) => panels.names.get(id) ?? id.slice(0, 8)}
        />
      )}
      {(!words || p.words === false) && p.hudChildren && (
        <section className={s.hud} aria-label="Now playing">
          {p.hudChildren}
        </section>
      )}
      {shown2 && p.words !== false && (
        <>
          {!p.noTiles && <Tiles m={shown2.m} reduceMotion={p.reduceMotion ?? false} />}
          <Caption
            m={shown2.m}
            {...(shown2.tail ? { mixingTail: shown2.tail } : {})}
            {...(p.onInspect ? { onOpen: p.onInspect } : {})}
          />
        </>
      )}
      {(p.bottomLeft || shown2?.m.chip) && (
        <div className={s.bottomLeft}>
          {/* The chip above the slot: the column grows upwards from its bottom, so the chip
              arriving as a transition ends never moves the rate card under the pointer (it
              took a click meant for Bad, in WebKit's end-to-end run). */}
          {shown2 && p.words !== false && (
            <ResultChip m={shown2.m} {...(p.onChip ? { onOpen: p.onChip } : {})} />
          )}
          {p.bottomLeft}
        </div>
      )}
      {p.children}
    </div>
  );
}

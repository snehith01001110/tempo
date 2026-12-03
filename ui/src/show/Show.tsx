// The console's main route (SH-04, ADR 0031): the show, with its controls over it (SH-06,
// section 2.5). While a set plays: the landscape, the words over it, the DJ's moments (SH-05),
// the rate card, and the controls that appear on input and fade 3 s after it: the top bar,
// the Next panel at the right edge (Take, requests), and Skip with Not this one and
// Technique at the bottom right. Before and after: the still states over the plain, or over
// the last picture, dimmed, with the top bar. Every key is on the `?` sheet; none acts while
// a field has focus.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useStatus } from "../api/hooks.tsx";
import { useCommand } from "../app/commands.ts";
import { useLibraryStatus, useMusicAction, usePickFolder } from "../app/music.tsx";
import { editing, NextCard, Requests } from "../control/ControlScreen.tsx";
import { Button } from "../design/primitives.tsx";
import { KeyHint } from "../host/kit.tsx";
import { RateCard } from "../screens/now/RateCard.tsx";
import { useControls } from "./controls.ts";
import { plainInput } from "./live.ts";
import { KeysSheet, TechniqueMenu, TopBar, toggleFullscreen } from "./ShowControls.tsx";
import { Stage } from "./Stage.tsx";
import { Still, type StillKind } from "./Still.tsx";
import type { SceneInput } from "./scene.ts";
import s from "./show.module.css";
import { useLiveShow, useReducedMotion } from "./useLiveShow.ts";

/** The buttons of a still state. */
function StillActions({ kind }: { kind: StillKind }) {
  const { run, pending } = useMusicAction();
  const { pick, pending: picking } = usePickFolder();
  const connection = useStatus((st) => st.connection);
  const live = connection === "live";
  if (kind === "stopped") {
    return (
      <>
        <Button
          variant="primary"
          size="large"
          pending={pending === "resume"}
          disabled={!live || pending !== null}
          onClick={() => void run("resume")}
        >
          Resume
        </Button>
        <Button
          size="large"
          pending={pending === "play"}
          disabled={!live || pending !== null}
          onClick={() => void run("play")}
        >
          Start over
        </Button>
      </>
    );
  }
  if (kind === "empty" || kind === "failed") {
    return (
      <Button
        variant="primary"
        size="large"
        pending={picking}
        disabled={connection === "offline" || connection === "stale"}
        onClick={() => void pick()}
      >
        {picking
          ? "Choose in the picker…"
          : kind === "empty"
            ? "Choose a music folder"
            : "Choose another folder"}
      </Button>
    );
  }
  return null;
}

/** The rate card is waiting for reasons: digits are its (1 to 6), not Take's. */
const rateWantsDigits = () =>
  document.querySelector('section[aria-label="Rate the transition"] fieldset') !== null;

export function Show() {
  const show = useLiveShow();
  const reduce = useReducedMotion();
  const lib = useLibraryStatus();
  const hasSet = useStatus((st) => st.status?.playing != null);
  const live = useStatus((st) => st.connection === "live");
  const connection = useStatus((st) => st.connection);
  const skip = useCommand("Skip");
  const veto = useCommand("Not this one");
  const take = useCommand("Take");
  const [keysOpen, setKeysOpen] = useState(false);
  const [techOpen, setTechOpen] = useState(false);
  const closeKeys = useCallback(() => setKeysOpen(false), []);
  const closeTech = useCallback(() => setTechOpen(false), []);
  // A banner that reports a fault now holds the controls up (the analysis notices do not).
  const banner = connection === "stale" || connection === "offline" || connection === "stalled";
  const controls = useControls({
    stopped: !hasSet,
    banner: banner || lib.state === "failed",
    open: keysOpen || techOpen,
  });

  // The last picture drawn, for Stopped (section 2.8).
  const lastPicture = useRef<{ t: number; input: SceneInput } | null>(null);
  const liveInput = show.input;
  const input = useCallback(
    (t: number) => {
      const i = liveInput(t);
      if (i.playing || i.transitions.length > 0) lastPicture.current = { t, input: i };
      return i;
    },
    [liveInput],
  );

  // Keys (the `?` sheet lists them all).
  const nextDetail = show.details.next;
  const send = useRef({ skip, veto, take, nextDetail, hasSet });
  send.current = { skip, veto, take, nextDetail, hasSet };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented) return;
      if (editing(document.activeElement)) return;
      const k = e.key;
      const c = send.current;
      if (k === "?") setKeysOpen((x) => !x);
      else if (k === "l" || k === "L") window.location.hash = "#/library";
      else if (k === "f" || k === "F") void toggleFullscreen();
      else if (!c.hasSet) return;
      else if (k === "s" || k === "S") void c.skip.send({ kind: "skip" });
      else if (k === "n" || k === "N") void c.veto.send({ kind: "veto" });
      else if (k === "t" || k === "T") setTechOpen((x) => !x);
      else if (k === "/") document.getElementById("request-search")?.focus();
      else if (/^[1-3]$/.test(k) && !rateWantsDigits()) {
        const others = c.nextDetail?.shortlist.filter((x) => !x.chosen) ?? [];
        const pick = others[Number(k) - 1];
        if (!pick) return;
        void c.take.send({ kind: "take", track: pick.track });
      } else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const stillKind: StillKind | null = hasSet
    ? null
    : lib.state === "stopped" || lib.state === "analysing" || lib.state === "failed"
      ? lib.state
      : lib.state === "ready"
        ? "ready"
        : "empty";
  const plain = useMemo(() => plainInput(reduce), [reduce]);
  const plainFn = useCallback(() => plain, [plain]);
  const zero = useCallback(() => 0, []);

  const topBar = (
    <div className={s.fade} data-shown={controls.shown}>
      <TopBar onKeys={() => setKeysOpen(true)} />
    </div>
  );
  const sheet = keysOpen && <KeysSheet onClose={closeKeys} />;

  if (stillKind) {
    const pic = stillKind === "stopped" ? lastPicture.current : null;
    const still = (
      <Still
        kind={stillKind}
        folder={lib.folder}
        pending={lib.pending}
        message={lib.message}
        actions={<StillActions kind={stillKind} />}
      />
    );
    return (
      <div className={s.screen} data-controls={controls.shown ? "shown" : "hidden"}>
        {/* Keyed by state: a Stage starts with no words, so a still never shows beside the
            last title for the one render before its words are worked out again. */}
        {pic ? (
          <Stage
            key="stopped"
            input={() => pic.input}
            clock={() => pic.t}
            hold
            next={null}
            dimmed
            words={false}
            bar
            hudChildren={still}
          >
            {topBar}
            {sheet}
          </Stage>
        ) : (
          <Stage
            key={`still-${stillKind}`}
            input={plainFn}
            clock={zero}
            hold
            next={null}
            bar
            hudChildren={still}
          >
            {topBar}
            {sheet}
          </Stage>
        )}
      </div>
    );
  }

  return (
    <div className={s.screen} data-controls={controls.shown ? "shown" : "hidden"}>
      <Stage
        key="live"
        input={input}
        clock={show.clock}
        next={show.next}
        fallback={show.fallback}
        xruns={show.xruns}
        moments={show.moments}
        mixingTail={show.mixingTail}
        reduceMotion={show.reduceMotion}
        bar
        // The Next panel lists the same candidates as the tiles, with Take: one place at a time.
        noTiles={controls.shown}
        bottomLeft={
          <div className={s.rate}>
            <RateCard />
          </div>
        }
      >
        {topBar}
        <aside
          id="show-next-panel"
          className={`${s.panel} ${s.fade}`}
          data-shown={controls.shown}
          aria-label="Next and requests"
        >
          <NextCard compact />
          <Requests compact />
        </aside>
        <div className={`${s.controls} ${s.fade}`} data-shown={controls.shown}>
          <fieldset className={s.steer} aria-label="Steer">
            {techOpen && <TechniqueMenu detail={nextDetail} onClose={closeTech} />}
            <Button
              onClick={() => void veto.send({ kind: "veto" })}
              pending={veto.pending}
              disabled={!live}
              title="Plan another song next"
            >
              Not this one <KeyHint k="N" />
            </Button>
            <Button
              aria-expanded={techOpen}
              disabled={!live || !nextDetail || nextDetail.techniques.length === 0}
              onClick={() => setTechOpen((x) => !x)}
              title="Choose how the next transition is made"
            >
              Technique <KeyHint k="T" />
            </Button>
          </fieldset>
          <Button
            variant="primary"
            size="large"
            pending={skip.pending}
            disabled={!live}
            onClick={() => void skip.send({ kind: "skip" })}
            aria-keyshortcuts="S"
            title="Ask the DJ to leave this track at the next good moment, within a minute; press again for sooner. During a transition, finish it sooner"
          >
            Skip
            <span aria-hidden="true">
              <KeyHint k="S" />
            </span>
          </Button>
        </div>
        {sheet}
      </Stage>
    </div>
  );
}

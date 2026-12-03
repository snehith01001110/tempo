// The room display (HU-09, ADR 0031): the same app at #/display, in its own window, a clean
// feed of the show (SH-04): the same scene as the console with no control, no rating and no
// error other than a lost connection. It reads its own connection and keeps a steady clock of
// what is heard; the director names the moment ten times a second (`data-scene`).

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { shallowEqual, useStatus, useStore } from "../api/hooks.tsx";
import { loadSettings, openLink } from "../host/channel.ts";
import { plainInput } from "../show/live.ts";
import { Stage } from "../show/Stage.tsx";
import { Still, type StillKind } from "../show/Still.tsx";
import type { SceneInput } from "../show/scene.ts";
import { useLiveShow, useReducedMotion } from "../show/useLiveShow.ts";
import { type Direction, direct } from "./director.ts";
import s from "./display.module.css";
import { LostVeil } from "./Other.tsx";

export function Display() {
  const [settings, setSettings] = useState(loadSettings);
  const [identify, setIdentify] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const show = useLiveShow(settings.syncOffsetMs);
  const clock = show.clock;
  const reduce = useReducedMotion();
  const store = useStore();
  const library = useStatus((st) => st.status?.library ?? null, shallowEqual);
  const playing = useStatus((st) => st.status?.playing != null);
  const running = show.running;
  const last = show.last;
  const next = show.upcoming;
  const nextDetail = show.details.next;

  // When the next transition's current recipe was first seen (a change restarts the reveal).
  const recipeSeen = useRef<{ key: string; at: number } | null>(null);
  const [direction, setDirection] = useState<Direction>({
    scene: "idle",
    step: null,
    progress: 0,
    startsIn: null,
    lost: false,
  });
  useEffect(() => {
    const tick = () => {
      const t = clock();
      const key = next ? `${next.id}:${next.recipe}` : "";
      if (recipeSeen.current?.key !== key) recipeSeen.current = { key, at: t };
      const st = store.getSnapshot();
      const d = direct({
        library: library?.state ?? "empty",
        playing,
        t,
        running,
        last,
        next,
        hasCandidates: (nextDetail?.shortlist.length ?? 0) > 0,
        recipeSince: recipeSeen.current.at,
        silenceMs: st.receivedAt === null ? null : performance.now() - st.receivedAt,
      });
      setDirection((old) =>
        shallowEqual(old, { ...d, progress: old.progress }) &&
        Math.abs(old.progress - d.progress) < 0.02
          ? old
          : d,
      );
    };
    tick();
    const timer = setInterval(tick, 100);
    return () => clearInterval(timer);
  }, [clock, store, library, playing, running, last, next, nextDetail]);

  // The link to the control screen.
  useEffect(() => {
    const ch = openLink((m) => {
      if (m.kind === "identify") {
        setIdentify(true);
        setTimeout(() => setIdentify(false), 3000);
      } else if (m.kind === "settings") {
        setSettings({ syncOffsetMs: m.syncOffsetMs, calm: m.calm });
      } else if (m.kind === "ask") presence();
    });
    if (!ch) return;
    const presence = () =>
      ch.post({
        kind: "presence",
        fullscreen: document.fullscreenElement !== null,
        width: window.innerWidth,
        height: window.innerHeight,
      });
    presence();
    const onFs = () => {
      setFullscreen(document.fullscreenElement !== null);
      presence();
    };
    document.addEventListener("fullscreenchange", onFs);
    window.addEventListener("resize", presence);
    return () => {
      ch.close();
      document.removeEventListener("fullscreenchange", onFs);
      window.removeEventListener("resize", presence);
    };
  }, []);

  // F or a click: fullscreen. The pointer hides after 3 s; the screen stays awake while playing.
  const [pointer, setPointer] = useState(true);
  useEffect(() => {
    let timer = setTimeout(() => setPointer(false), 3000);
    const move = () => {
      setPointer(true);
      clearTimeout(timer);
      timer = setTimeout(() => setPointer(false), 3000);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === "f" || e.key === "F")
        void document.documentElement.requestFullscreen?.().catch(() => undefined);
    };
    const click = () => void document.documentElement.requestFullscreen?.().catch(() => undefined);
    window.addEventListener("pointermove", move);
    window.addEventListener("keydown", key);
    window.addEventListener("click", click);
    return () => {
      clearTimeout(timer);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("keydown", key);
      window.removeEventListener("click", click);
    };
  }, []);
  useEffect(() => {
    const nav = navigator as Navigator & {
      wakeLock?: { request(type: "screen"): Promise<{ release(): Promise<void> }> };
    };
    if (!playing || !nav.wakeLock) return;
    let lock: { release(): Promise<void> } | null = null;
    const take = () => {
      if (document.visibilityState === "visible")
        void nav.wakeLock
          ?.request("screen")
          .then((l) => {
            lock = l;
          })
          .catch(() => undefined);
    };
    take();
    document.addEventListener("visibilitychange", take);
    return () => {
      document.removeEventListener("visibilitychange", take);
      void lock?.release().catch(() => undefined);
    };
  }, [playing]);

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
  const plain = useMemo(() => plainInput(reduce), [reduce]);
  const plainFn = useCallback(() => plain, [plain]);
  const zero = useCallback(() => 0, []);
  const kind: StillKind | null = playing
    ? null
    : library?.state === "stopped" ||
        library?.state === "analysing" ||
        library?.state === "failed" ||
        library?.state === "ready"
      ? library.state
      : "empty";
  const pic = kind === "stopped" ? lastPicture.current : null;
  const still = kind ? (
    <Still
      kind={kind}
      folder={library?.folder ?? null}
      pending={library?.pending ?? null}
      startsAfter={library?.starts_after ?? null}
      startsInS={library?.starts_in_s ?? null}
      message={library?.message ?? null}
    />
  ) : null;
  let scene: React.ReactNode;
  if (!kind) {
    scene = (
      <Stage
        key="live"
        input={input}
        clock={clock}
        next={show.next}
        fallback={show.fallback}
        xruns={show.xruns}
        moments={show.moments}
        mixingTail={show.mixingTail}
        reduceMotion={show.reduceMotion}
      />
    );
  } else if (pic) {
    scene = (
      <Stage
        key="stopped"
        input={() => pic.input}
        clock={() => pic.t}
        hold
        next={null}
        dimmed
        words={false}
        hudChildren={still}
      />
    );
  } else {
    scene = (
      <Stage
        key={`still-${kind}`}
        input={plainFn}
        clock={zero}
        hold
        next={null}
        hudChildren={still}
      />
    );
  }
  return (
    <div
      className={s.screen}
      style={{ cursor: pointer ? "default" : "none" }}
      data-scene={direction.scene}
      data-step={direction.step ?? ""}
    >
      {scene}
      {!fullscreen && pointer && (
        <div className={s.hint} role="note">
          Drag this window to the TV, then press F
        </div>
      )}
      {identify && <div className={s.identify}>DISPLAY</div>}
      {direction.lost && <LostVeil />}
    </div>
  );
}

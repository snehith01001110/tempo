// The room display (HU-09, HU-12): the same app at #/display, in its own window, on the TV.
// It reads its own connection, keeps a steady clock of what is heard, and lets the director
// pick the scene ten times a second; waveforms draw every frame from the clock.

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { shallowEqual, useStatus, useStore } from "../api/hooks.tsx";
import type { TrackView, TransitionView } from "../api/types.gen.ts";
import { useLibrary } from "../app/library.tsx";
import { channel, type HostMessage, loadSettings } from "../host/channel.ts";
import { HeardClock } from "../host/clock.ts";
import { setPerfScene } from "../host/perf.ts";
import { useTransitionDetail, useVisuals } from "../host/visuals.tsx";
import { type Direction, direct } from "./director.ts";
import s from "./display.module.css";
import { Mix } from "./Mix.tsx";
import { Analysing, Idle, LostVeil, SettleLine, Stopped } from "./Other.tsx";
import { Reveal } from "./Reveal.tsx";
import { Solo } from "./Solo.tsx";

const same = (a: TransitionView | null, b: TransitionView | null) =>
  a?.id === b?.id && a?.recipe === b?.recipe && a?.start_s === b?.start_s && a?.end_s === b?.end_s;

/** The heard time, steady, read every frame. */
function useHeardClock(syncOffsetMs: number) {
  const store = useStore();
  const clock = useRef(new HeardClock());
  useEffect(() => {
    let last: unknown = null;
    const take = () => {
      const st = store.getSnapshot();
      if (st.status && st.status !== last && st.receivedAt !== null) {
        last = st.status;
        clock.current.push(st.status, st.receivedAt);
      }
    };
    take();
    return store.subscribe(take);
  }, [store]);
  return useCallback(() => {
    const now = performance.now();
    return (clock.current.time(now) ?? 0) - syncOffsetMs / 1000;
  }, [syncOffsetMs]);
}

export function Display() {
  const [settings, setSettings] = useState(loadSettings);
  const [identify, setIdentify] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const clock = useHeardClock(settings.syncOffsetMs);
  const store = useStore();
  const library = useStatus((st) => st.status?.library ?? null, shallowEqual);
  const playing = useStatus((st) => st.status?.playing ?? null, shallowEqual);
  const running = useStatus((st) => st.status?.transition ?? null, same);
  const last = useStatus((st) => st.status?.last_transition ?? null, same);
  const next = useStatus(
    (st) => st.status?.pending_skip?.transition ?? st.status?.upcoming[0] ?? null,
    same,
  );
  const outputLufs = useStatus((st) => st.status?.metrics.output_lufs ?? null);
  const lib = useLibrary();
  const tracks = useMemo(() => {
    const m = new Map<string, TrackView>();
    if (lib.kind === "ready") for (const t of lib.library.tracks) m.set(t.id, t);
    return m;
  }, [lib]);
  const nextDetail = useTransitionDetail(next?.id ?? null, next?.recipe ?? null);
  const runningDetail = useTransitionDetail(running?.id ?? null, running?.recipe ?? null);
  const lastDetail = useTransitionDetail(last?.id ?? null, last?.recipe ?? null, true);
  const ids = useMemo(
    () =>
      [
        playing?.track.id,
        next?.from.id,
        next?.to.id,
        running?.from.id,
        running?.to.id,
        ...(nextDetail?.shortlist.map((c) => c.track) ?? []),
      ].filter((x): x is string => Boolean(x)),
    [playing, next, running, nextDetail],
  );
  const visuals = useVisuals(ids);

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
        playing: playing !== null,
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
    const ch = channel();
    if (!ch) return;
    const presence = () =>
      ch.postMessage({
        kind: "presence",
        fullscreen: document.fullscreenElement !== null,
        width: window.innerWidth,
        height: window.innerHeight,
      } satisfies HostMessage);
    ch.onmessage = (e: MessageEvent<HostMessage>) => {
      if (e.data.kind === "identify") {
        setIdentify(true);
        setTimeout(() => setIdentify(false), 3000);
      } else if (e.data.kind === "settings") {
        setSettings({ syncOffsetMs: e.data.syncOffsetMs, calm: e.data.calm });
      } else if (e.data.kind === "ask") presence();
    };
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

  setPerfScene(direction.scene);
  const t = clock();
  let scene: React.ReactNode = null;
  switch (direction.scene) {
    case "idle":
      scene = <Idle />;
      break;
    case "analysing":
      scene = <Analysing left={library?.pending ?? null} />;
      break;
    case "stopped":
      scene = <Stopped />;
      break;
    case "mix":
      scene = runningDetail ? (
        <Mix visuals={visuals} transition={runningDetail} tracks={tracks} clock={clock} time={t} />
      ) : null;
      break;
    case "reveal":
      scene =
        nextDetail && playing ? (
          <Reveal
            visuals={visuals}
            transition={nextDetail}
            tracks={tracks}
            step={settings.calm && direction.step === "align" ? "plan" : (direction.step ?? "hold")}
            progress={settings.calm ? 1 : direction.progress}
            time={nextDetail.pivot_s}
            outgoingPosition={nextDetail.spec.outgoing_s}
            startsIn={direction.startsIn ?? 0}
          />
        ) : null;
      break;
    default:
      break;
  }
  if (!scene && playing) {
    const at = store.getSnapshot().status?.heard_s ?? t;
    scene = (
      <>
        <Solo
          visuals={visuals}
          track={playing.track}
          position={playing.position_s ?? 0}
          rate={playing.rate ?? 1}
          at={at}
          clock={clock}
          nextMixIn={direction.startsIn}
          exitS={nextDetail?.spec.outgoing_s ?? null}
          outputLufs={outputLufs}
        />
        {direction.scene === "settle" && last && (
          <div style={{ position: "absolute", left: "5vmin", bottom: "1.5vmin" }}>
            <SettleLine
              template={last.template}
              seconds={last.end_s - last.start_s}
              measured={lastDetail?.measured ?? null}
            />
          </div>
        )}
      </>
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

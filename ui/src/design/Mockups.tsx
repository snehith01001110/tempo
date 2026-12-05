// Static mock-ups of every display scene and of the control screen (HU-08), frozen on the
// recorded fixture set, for the owner to judge before the scenes are wired live. Kit builds
// only: `#/mock` lists them, `#/mock/<name>` shows one. The index lists every state of the
// show first (SH-11), each a query of `#/mock/show`.

import { type ReactNode, useMemo } from "react";
import { StatusProvider } from "../api/hooks.tsx";
import { replayClient, replaySocket } from "../api/mock.ts";
import { StatusStore } from "../api/status.ts";
import type { TrackView } from "../api/types.gen.ts";
import { ClientProvider } from "../app/deps.tsx";
import { ToastProvider } from "../app/toasts.tsx";
import { ControlScreen } from "../control/ControlScreen.tsx";
import s from "../display/display.module.css";
import { Mix } from "../display/Mix.tsx";
import type { Visuals } from "../display/model.ts";
import { Analysing, Idle, LostVeil, SettleLine } from "../display/Other.tsx";
import { Reveal, type RevealStep } from "../display/Reveal.tsx";
import { Solo } from "../display/Solo.tsx";
import { fixtureVisuals, showStates } from "../show/lookbook.ts";
import { ShowFrame } from "../show/ShowFrame.tsx";
import {
  fromBase64,
  recordedLibrary,
  recordedSet,
  recordedVisuals,
  statuses,
} from "../test/recording.ts";
import { parseWaveform } from "../waveform/data.ts";

export const MOCKUPS = [
  "solo",
  "reveal-candidates",
  "reveal-lock",
  "reveal-align",
  "reveal-plan",
  "reveal-hold",
  "mix",
  "settle",
  "idle",
  "analysing",
  "lost",
  "control",
  "show",
] as const;

function useFixtures() {
  return useMemo(() => {
    const v: Visuals = { details: new Map(), waveforms: new Map() };
    for (const [id, t] of Object.entries(recordedVisuals.tracks)) {
      v.details.set(id, t.detail);
      const w = t.waveform ? parseWaveform(fromBase64(t.waveform)) : null;
      if (w) v.waveforms.set(id, w);
    }
    const tracks = new Map<string, TrackView>(
      recordedLibrary.tracks.map((t) => [
        t.id,
        { id: t.id, name: t.name, title: t.title, artist: t.artist },
      ]),
    );
    const planned = Object.values(recordedVisuals.transitions.planned)[0] ?? null;
    const running = Object.values(recordedVisuals.transitions.running)[0] ?? null;
    const solo = statuses().find(
      (x) => x.playing?.position_s != null && x.transition === null && x.upcoming.length > 0,
    );
    return { v, tracks, planned, running, solo };
  }, []);
}

function Screen({ children }: { children: ReactNode }) {
  return <div className={s.screen}>{children}</div>;
}

export function Mockup({ name }: { name: string }) {
  const f = useFixtures();
  if (name === "control") return <ControlMock />;
  if (name === "show") return <ShowFrame search={window.location.search} />;
  const step = name.startsWith("reveal-") ? (name.slice(7) as RevealStep) : null;
  if (name === "solo" && f.solo?.playing) {
    const p = f.solo.playing;
    const next = f.solo.upcoming[0];
    return (
      <Screen>
        <Solo
          visuals={f.v}
          track={p.track}
          position={p.position_s ?? 0}
          rate={p.rate ?? 1}
          at={f.solo.heard_s}
          nextMixIn={next ? next.start_s - f.solo.heard_s + 120 : null}
          exitS={f.planned?.spec.outgoing_s ?? null}
          outputLufs={f.solo.metrics.output_lufs}
        />
      </Screen>
    );
  }
  if (step && f.planned) {
    return (
      <Screen>
        <Reveal
          visuals={f.v}
          transition={f.planned}
          tracks={f.tracks}
          step={step}
          progress={step === "align" ? 0.55 : 1}
          time={f.planned.pivot_s}
          outgoingPosition={f.planned.spec.outgoing_s}
          startsIn={22}
        />
      </Screen>
    );
  }
  if ((name === "mix" || name === "settle") && f.running) {
    const t = f.running.pivot_s + (name === "mix" ? 1.5 : 0);
    return (
      <Screen>
        <Mix visuals={f.v} transition={f.running} tracks={f.tracks} time={t} />
        {name === "settle" && (
          <div style={{ position: "absolute", left: "5vmin", bottom: "5vmin" }}>
            <SettleLine
              template={f.running.template}
              seconds={f.running.end_s - f.running.start_s}
              measured={{
                passed: true,
                hole_lu: 1.2,
                jump_db: 0.4,
                beat_median_ms: null,
                failures: [],
                mix_start_s: 0,
                mix_lufs: [],
              }}
            />
          </div>
        )}
      </Screen>
    );
  }
  if (name === "idle")
    return (
      <Screen>
        <Idle />
      </Screen>
    );
  if (name === "analysing")
    return (
      <Screen>
        <Analysing left={37} />
      </Screen>
    );
  if (name === "lost" && f.solo?.playing) {
    return (
      <Screen>
        <div style={{ opacity: 0.45 }}>
          <Solo
            visuals={f.v}
            track={f.solo.playing.track}
            position={f.solo.playing.position_s ?? 0}
            rate={1}
            at={f.solo.heard_s}
            nextMixIn={null}
            exitS={null}
          />
        </div>
        <LostVeil />
      </Screen>
    );
  }
  return <p>No fixture for {name}.</p>;
}

/** The control screen on one recorded status, with the recorded visuals. */
function ControlMock() {
  const { store, client } = useMemo(() => {
    const pick = recordedSet.filter(
      (e) => "status" in e && e.status.upcoming.length > 0 && e.status.playing?.position_s != null,
    );
    const one = pick.slice(0, 1);
    return {
      store: new StatusStore({ url: "mock", createSocket: replaySocket(one, 60_000) }),
      client: replayClient(recordedSet, recordedLibrary),
    };
  }, []);
  return (
    <StatusProvider store={store}>
      <ClientProvider client={client}>
        <ToastProvider>
          <main style={{ padding: "var(--space-5)", maxWidth: 1280 }}>
            <ControlScreen />
          </main>
        </ToastProvider>
      </ClientProvider>
    </StatusProvider>
  );
}

export function MockupIndex() {
  const states = useMemo(() => showStates(fixtureVisuals()), []);
  return (
    <main style={{ padding: "var(--space-5)" }}>
      <h1>Mock-ups</h1>
      <h2>The show</h2>
      <p>Every state of the show, frozen on the recorded fixture set (SH-11).</p>
      <ul aria-label="States of the show">
        {states.map((st) => (
          <li key={st.name}>
            <a href={`?${st.query}#/mock/show`}>{st.name}</a>
          </li>
        ))}
      </ul>
      <h2>The M9 scenes</h2>
      <ul aria-label="M9 scenes">
        {MOCKUPS.map((m) => (
          <li key={m}>
            <a href={`#/mock/${m}`}>{m}</a>
          </li>
        ))}
      </ul>
    </main>
  );
}

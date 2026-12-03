// The frame every view sits in: header with the set clock and connection state, connection
// banner, the view, and the engine's health.

import { type ReactNode, useId } from "react";
import { useClock, useStatus } from "../api/hooks.tsx";
import type { Connection } from "../api/status.ts";
import { clock } from "../design/format.ts";
import { Badge, type Tone } from "../design/primitives.tsx";
import { DisplayButton } from "../host/DisplayButton.tsx";
import { ConnectionBanner } from "./ConnectionBanner.tsx";
import { HealthStrip } from "./HealthStrip.tsx";
import { FolderButton, LibraryBanner, StopButton } from "./music.tsx";
import { ROUTES, type Route } from "./route.ts";
import s from "./shell.module.css";

const CONNECTION: Record<Connection, { label: string; tone: Tone }> = {
  connecting: { label: "connecting", tone: "neutral" },
  live: { label: "live", tone: "ok" },
  stalled: { label: "stalled", tone: "warn" },
  stale: { label: "reconnecting", tone: "danger" },
  offline: { label: "offline", tone: "danger" },
};

function SetClock() {
  const { now_s } = useClock();
  return (
    <span role="timer" aria-label="Set time" title="Time since the set started">
      {clock(now_s)}
    </span>
  );
}

export function Shell({ route, children }: { route: Route; children: ReactNode }) {
  // The show (ADR 0031) fills the window, its controls over it; the other views scroll.
  const show = route === "now";
  const connection = useStatus((st) => st.connection);
  // Exposed for end-to-end tests: a restart of the engine changes it.
  const session = useStatus((st) => st.status?.session_id ?? "");
  const main = useId();
  const c = CONNECTION[connection];
  return (
    <div className={show ? s.showShell : s.shell} data-session={session}>
      <a
        className={s.skip}
        href={`#${main}`}
        onClick={(e) => {
          e.preventDefault();
          document.getElementById(main)?.focus();
        }}
      >
        Skip to content
      </a>
      {/* On the show the top bar over it takes the header's place (SH-06). */}
      {!show && (
        <header className={s.header}>
          <h1 className={s.brand}>dj</h1>
          <nav className={s.nav} aria-label="Views">
            {ROUTES.map((r) => (
              <a
                key={r.id}
                className={s.navLink}
                href={`#/${r.id}`}
                aria-current={r.id === route ? "page" : undefined}
              >
                {r.label}
              </a>
            ))}
          </nav>
          <FolderButton />
          <StopButton />
          <DisplayButton />
          <div className={s.clock}>
            <SetClock />
            <Badge tone={c.tone}>
              <span className="visually-hidden">Engine connection: </span>
              {c.label}
            </Badge>
          </div>
        </header>
      )}
      <ConnectionBanner />
      <LibraryBanner />
      <main
        id={main}
        className={show ? s.showMain : s.main}
        tabIndex={-1}
        data-dimmed={connection !== "live" && connection !== "connecting"}
      >
        {children}
      </main>
      {!show && <HealthStrip />}
    </div>
  );
}

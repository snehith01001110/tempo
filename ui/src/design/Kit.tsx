// Every primitive in every state, for review and for the in-browser accessibility check
// (UI-18). Included in development builds, and in production builds made with VITE_KIT=1.

import { useState } from "react";
import { clock, countdown, minutes, trackLabel } from "./format.ts";
import {
  Badge,
  Banner,
  Button,
  Meter,
  Panel,
  ProgressBar,
  Stat,
  ToastRegion,
} from "./primitives.tsx";

export function Kit() {
  const [theme, setTheme] = useState<"dark" | "light">(
    () => (document.documentElement.dataset.theme as "dark" | "light" | undefined) ?? "dark",
  );
  const switchTheme = () => {
    const next = theme === "dark" ? "light" : "dark";
    document.documentElement.dataset.theme = next;
    setTheme(next);
  };
  return (
    <main
      style={{ display: "grid", gap: "var(--space-5)", padding: "var(--space-5)", maxWidth: 1100 }}
    >
      <header style={{ display: "flex", alignItems: "center", gap: "var(--space-4)" }}>
        <h1 style={{ margin: 0, fontSize: "var(--text-xl)" }}>Component kit</h1>
        <Button onClick={switchTheme}>Theme: {theme}</Button>
      </header>

      <Panel title="Buttons">
        <div style={{ display: "flex", flexWrap: "wrap", gap: "var(--space-3)" }}>
          <Button variant="primary">Primary</Button>
          <Button>Secondary</Button>
          <Button variant="danger">Danger</Button>
          <Button variant="primary" pending>
            Pending
          </Button>
          <Button disabled>Disabled</Button>
          <Button variant="primary" size="large">
            Skip
          </Button>
        </div>
      </Panel>

      <Panel title="Stats and badges">
        <div style={{ display: "flex", flexWrap: "wrap", gap: "var(--space-6)" }}>
          <Stat label="Neutral" value="256 µs" />
          <Stat label="OK" value="0" tone="ok" />
          <Stat label="Warning" value="3.2 dB" tone="warn" />
          <Stat label="Danger" value="2 xruns" tone="danger" />
        </div>
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "var(--space-3)",
            marginTop: "var(--space-4)",
          }}
        >
          <Badge>neutral</Badge>
          <Badge tone="ok">live</Badge>
          <Badge tone="warn">stalled</Badge>
          <Badge tone="danger">offline</Badge>
        </div>
      </Panel>

      <Panel title="Meters and progress">
        <div style={{ display: "grid", gap: "var(--space-4)" }}>
          <Meter label="Neutral at 40%" value={40} max={100} />
          <Meter label="OK at 90%" value={90} max={100} tone="ok" />
          <Meter label="Warning at 60%" value={60} max={100} tone="warn" />
          <Meter label="Danger at 15%" value={15} max={100} tone="danger" />
          <ProgressBar
            label="Track at 1:23 of 6:12"
            value={83}
            max={372}
            valueText="1:23 of 6:12"
          />
          <ProgressBar label="Position unknown" value={null} max={372} />
        </div>
      </Panel>

      <Panel title="Banners">
        <div style={{ display: "grid", gap: "var(--space-3)" }}>
          <Banner>Connecting to the engine…</Banner>
          <Banner tone="warn">The engine is not advancing. Check the output device.</Banner>
          <Banner tone="danger">
            Connection lost. Reconnecting; showing the last known state.
          </Banner>
        </div>
      </Panel>

      <Panel title="Formatting">
        <ul>
          <li>clock(4321.4) = {clock(4321.4)}</li>
          <li>minutes(83.9) = {minutes(83.9)}</li>
          <li>countdown(412.6, 400) = {countdown(412.6, 400)}</li>
          <li>
            trackLabel = {trackLabel({ name: "house_124_am", title: "Morning", artist: "Ana" })}
          </li>
        </ul>
      </Panel>

      <ToastRegion
        onDismiss={() => {}}
        toasts={[
          { id: "1", title: "Skipping", detail: "In 6 s, at 0:06:52", tone: "ok" },
          { id: "2", title: "Refused", detail: "already playing or played", tone: "warn" },
          {
            id: "3",
            title: "Engine unavailable",
            detail: "The command was not applied.",
            tone: "danger",
          },
        ]}
      />
    </main>
  );
}

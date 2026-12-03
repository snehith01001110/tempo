import "./design/tokens.css";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createClient } from "./api/client.ts";
import { eventsUrl, StatusStore } from "./api/status.ts";
import { takeToken } from "./api/token.ts";
import { App } from "./app/App.tsx";

async function start(el: HTMLElement) {
  // The component kit: development builds, or production builds made with VITE_KIT=1. The
  // condition is static, so other production builds leave the kit out entirely.
  if (
    (import.meta.env.DEV || import.meta.env.VITE_KIT === "1") &&
    window.location.hash === "#/kit"
  ) {
    const { Kit } = await import("./design/Kit.tsx");
    createRoot(el).render(
      <StrictMode>
        <Kit />
      </StrictMode>,
    );
    return;
  }
  // Mock-ups of the host UI on recorded data (HU-08): kit builds only.
  if (
    (import.meta.env.DEV || import.meta.env.VITE_KIT === "1") &&
    window.location.hash.startsWith("#/mock")
  ) {
    const { Mockup, MockupIndex } = await import("./design/Mockups.tsx");
    const name = window.location.hash.replace(/^#\/mock\/?/, "");
    createRoot(el).render(
      <StrictMode>{name ? <Mockup name={name} /> : <MockupIndex />}</StrictMode>,
    );
    window.addEventListener("hashchange", () => window.location.reload());
    return;
  }

  let store: StatusStore;
  let client: ReturnType<typeof createClient>;
  if (import.meta.env.VITE_MOCK === "1") {
    // Mock mode: a recorded set, no engine (UI-14).
    const [{ replayClient, replaySocket }, { recordedLibrary, recordedSet }] = await Promise.all([
      import("./api/mock.ts"),
      import("./test/recording.ts"),
    ]);
    store = new StatusStore({ url: "mock", createSocket: replaySocket(recordedSet) });
    client = replayClient(recordedSet, recordedLibrary);
  } else {
    // The engine's token: out of the address bar, into memory, before the first request.
    takeToken();
    store = new StatusStore({ url: eventsUrl() });
    client = createClient({ sessionId: () => store.getSnapshot().status?.session_id ?? null });
  }

  createRoot(el).render(
    <StrictMode>
      <App store={store} client={client} />
    </StrictMode>,
  );
}

const root = document.getElementById("root");
if (root) void start(root);

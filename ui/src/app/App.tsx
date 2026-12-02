// The app: providers, then the shell with the current view.

import type { Client } from "../api/client.ts";
import { StatusProvider } from "../api/hooks.tsx";
import type { StatusStore } from "../api/status.ts";
import { Display } from "../display/Display.tsx";
import { Health } from "../screens/health/Health.tsx";
import { Library } from "../screens/library/Library.tsx";
import { SetLog } from "../screens/log/SetLog.tsx";
import { NowPlaying } from "../screens/now/NowPlaying.tsx";
import { ClientProvider } from "./deps.tsx";
import { ErrorBoundary } from "./ErrorBoundary.tsx";
import { useRoute } from "./route.ts";
import { Shell } from "./Shell.tsx";
import { ToastProvider } from "./toasts.tsx";

function View() {
  const route = useRoute();
  // The room display (HU-09): its own window, no control shell.
  if (route === "display") {
    return (
      <ErrorBoundary key={route}>
        <Display />
      </ErrorBoundary>
    );
  }
  return (
    <Shell route={route}>
      <ErrorBoundary key={route}>
        {route === "now" && <NowPlaying />}
        {route === "library" && <Library />}
        {route === "log" && <SetLog />}
        {route === "health" && <Health />}
      </ErrorBoundary>
    </Shell>
  );
}

export function App({ store, client }: { store: StatusStore; client: Client }) {
  return (
    <StatusProvider store={store}>
      <ClientProvider client={client}>
        <ToastProvider>
          <View />
        </ToastProvider>
      </ClientProvider>
    </StatusProvider>
  );
}

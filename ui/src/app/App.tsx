// The app: providers, then the shell with the current view.

import type { Client } from "../api/client.ts";
import { StatusProvider } from "../api/hooks.tsx";
import type { StatusStore } from "../api/status.ts";
import { Display } from "../display/Display.tsx";
import { sheetOf } from "../show/Sheet.tsx";
import { Show } from "../show/Show.tsx";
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
  // Library, Set log and Health are sheets over the show (SH-08): the show stays mounted, so
  // the scene keeps running behind them.
  return (
    <Shell>
      <ErrorBoundary key="show">
        <Show sheet={sheetOf(route)} />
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

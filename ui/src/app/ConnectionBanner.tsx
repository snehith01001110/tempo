import { useEffect, useState } from "react";
import { useStatus } from "../api/hooks.tsx";
import { Banner } from "../design/primitives.tsx";
import { useClient } from "./deps.tsx";

/** How often the engine is asked whether it accepts this page's key while disconnected. */
const KEY_CHECK_MS = 3000;

/**
 * Whether the engine refuses this page's API token (RL-05): asked only while the connection
 * is not live, since a refused WebSocket looks like an unreachable engine to the page.
 */
function useKeyRefused(down: boolean): boolean {
  const client = useClient();
  const [refused, setRefused] = useState(false);
  useEffect(() => {
    if (!down || !client.checkKey) {
      setRefused(false);
      return;
    }
    let live = true;
    const ask = () =>
      client.checkKey?.().then((r) => {
        if (live) setRefused(r === "refused");
      });
    void ask();
    const timer = setInterval(() => void ask(), KEY_CHECK_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [client, down]);
  return refused;
}

/** Says when what is on screen may not be the engine's current state. */
export function ConnectionBanner() {
  const { connection, hasStatus, deviceError } = useStatus(
    (s) => ({
      connection: s.connection,
      hasStatus: s.status !== null,
      deviceError: s.status?.metrics.device_error ?? null,
    }),
    (a, b) =>
      a.connection === b.connection &&
      a.hasStatus === b.hasStatus &&
      a.deviceError === b.deviceError,
  );
  const down = connection !== "live" && connection !== "stalled";
  const refused = useKeyRefused(down);
  if (down && refused) {
    return (
      <Banner tone="danger">
        The engine did not accept this page's key: it has restarted with a new one. Open the console
        again from the link the engine printed (scripts/console opens it for you).
      </Banner>
    );
  }
  switch (connection) {
    case "live":
      return null;
    case "connecting":
      return hasStatus ? null : <Banner>Connecting to the engine…</Banner>;
    case "stalled":
      return (
        <Banner tone="warn">
          {deviceError
            ? `The engine is reachable but its clock has stopped: the output device cannot be ` +
              `opened (${deviceError}). The engine keeps trying, and tries at once when another ` +
              "output is chosen in macOS."
            : "The engine is reachable but its clock has stopped. Check the output device; the " +
              "engine reopens a lost device on its own."}
        </Banner>
      );
    case "stale":
    case "offline":
      return (
        <Banner tone="danger">
          {hasStatus
            ? "Connection to the engine lost. Reconnecting; the screen shows the last known state."
            : "Cannot reach the engine. Is dj serve running? Retrying."}
        </Banner>
      );
  }
}

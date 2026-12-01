import { useStatus } from "../api/hooks.tsx";
import { Banner } from "../design/primitives.tsx";

/** Says when what is on screen may not be the engine's current state. */
export function ConnectionBanner() {
  const { connection, hasStatus } = useStatus(
    (s) => ({ connection: s.connection, hasStatus: s.status !== null }),
    (a, b) => a.connection === b.connection && a.hasStatus === b.hasStatus,
  );
  switch (connection) {
    case "live":
      return null;
    case "connecting":
      return hasStatus ? null : <Banner>Connecting to the engine…</Banner>;
    case "stalled":
      return (
        <Banner tone="warn">
          The engine is reachable but its clock has stopped. Check the output device; the engine
          reopens a lost device on its own.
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

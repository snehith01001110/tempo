// What the control screen and the display tell each other (HU-09), over a BroadcastChannel:
// only things the engine does not know. Presence, "identify", the TV's sync offset and the
// calm switch. Engine state never travels this way; each window has its own connection.
// `localhost` and `127.0.0.1` are different origins: the channel only links windows opened
// from each other. The display works without it, on defaults.

import { withToken } from "../api/token.ts";

export type HostMessage =
  | { kind: "presence"; fullscreen: boolean; width: number; height: number }
  | { kind: "identify" }
  | { kind: "settings"; syncOffsetMs: number; calm: boolean }
  | { kind: "ask" };

const NAME = "dj-host";

/** One window's end of the channel. Posting after `close` does nothing. */
export interface HostLink {
  post(message: HostMessage): void;
  close(): void;
}

/**
 * Opens the channel, calling `onMessage` for each message from another window; null where
 * the browser has no BroadcastChannel. Open it inside an effect and close that same link in
 * the effect's clean-up: under React's StrictMode an effect runs, is cleaned up and runs
 * again, and a channel kept across that is closed and then posted to ("Channel is closed"),
 * which left the development build blank (SH-01).
 */
export function openLink(onMessage: (message: HostMessage) => void): HostLink | null {
  if (typeof BroadcastChannel !== "function") return null;
  const ch = new BroadcastChannel(NAME);
  let open = true;
  ch.onmessage = (e: MessageEvent<HostMessage>) => {
    if (open) onMessage(e.data);
  };
  return {
    post(message) {
      if (!open) return;
      try {
        ch.postMessage(message);
      } catch {
        // Closed underneath us (the page is going away): nothing to tell.
      }
    },
    close() {
      if (!open) return;
      open = false;
      ch.onmessage = null;
      ch.close();
    },
  };
}

export interface HostSettings {
  /** The TV's own delay: the display draws this much earlier than it hears, ms. */
  syncOffsetMs: number;
  /** Fewer moving parts: scene changes cross-fade, the reveal shows final frames. */
  calm: boolean;
}

const KEY = "dj.host.settings";

export function loadSettings(): HostSettings {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<HostSettings>;
    return { syncOffsetMs: Number(v.syncOffsetMs) || 0, calm: Boolean(v.calm) };
  } catch {
    return { syncOffsetMs: 0, calm: false };
  }
}

export function saveSettings(s: HostSettings) {
  try {
    localStorage.setItem(KEY, JSON.stringify(s));
  } catch {
    // Settings stay for this page only.
  }
}

/** Opens the display (or brings it forward), on another screen when the browser can. */
export async function openDisplay(): Promise<"opened" | "placed"> {
  // A new page: it gets the API token in its address and moves it out at once (RL-05).
  const url = withToken(`${window.location.pathname}#/display`);
  const w = window as unknown as {
    getScreenDetails?: () => Promise<{
      screens: {
        isPrimary: boolean;
        availLeft: number;
        availTop: number;
        availWidth: number;
        availHeight: number;
      }[];
    }>;
  };
  if (typeof w.getScreenDetails === "function") {
    try {
      const details = await w.getScreenDetails();
      const other = details.screens.find((s) => !s.isPrimary);
      if (other) {
        window.open(
          url,
          "dj-display",
          `left=${other.availLeft},top=${other.availTop},width=${other.availWidth},height=${other.availHeight}`,
        );
        return "placed";
      }
    } catch {
      // Refused or unavailable: the manual way.
    }
  }
  window.open(url, "dj-display", "width=1280,height=720");
  return "opened";
}

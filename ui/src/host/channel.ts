// What the control screen and the display tell each other (HU-09), over a BroadcastChannel:
// only things the engine does not know. Presence, "identify", the TV's sync offset and the
// calm switch. Engine state never travels this way; each window has its own connection.
// `localhost` and `127.0.0.1` are different origins: the channel only links windows opened
// from each other. The display works without it, on defaults.

export type HostMessage =
  | { kind: "presence"; fullscreen: boolean; width: number; height: number }
  | { kind: "identify" }
  | { kind: "settings"; syncOffsetMs: number; calm: boolean }
  | { kind: "ask" };

const NAME = "dj-host";

export function channel(): BroadcastChannel | null {
  return typeof BroadcastChannel === "function" ? new BroadcastChannel(NAME) : null;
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
  const url = `${window.location.pathname}#/display`;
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

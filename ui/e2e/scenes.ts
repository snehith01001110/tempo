// Which scenes the room display went through. A short transition (a one-bar echo-out after
// "Skip" twice) holds the mix scene for about two seconds; polling `data-scene` from the test
// can fall between two looks and never see it. The page records every scene it shows, as it
// shows it, and the test asks the page.

import type { Page } from "@playwright/test";

type Watched = Window & { __djScenes?: string[] };

/** Starts (or restarts) recording the display's scenes in `page`. */
export async function watchScenes(page: Page): Promise<void> {
  await page.evaluate(() => {
    const w = window as Watched;
    const seen: string[] = [];
    const note = (v: string | null) => {
      if (v && seen[seen.length - 1] !== v) seen.push(v);
    };
    w.__djScenes = seen;
    for (const el of document.querySelectorAll("[data-scene]")) note(el.getAttribute("data-scene"));
    new MutationObserver((records) => {
      // Stop once a later call started a new record.
      if (w.__djScenes !== seen) return;
      for (const r of records) {
        if (r.type !== "attributes") continue;
        note(r.oldValue);
        note((r.target as Element).getAttribute("data-scene"));
      }
      for (const el of document.querySelectorAll("[data-scene]")) {
        note(el.getAttribute("data-scene"));
      }
    }).observe(document.body, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeOldValue: true,
      attributeFilter: ["data-scene"],
    });
  });
}

/** The scenes shown since `watchScenes`, in order, without repeats in a row. */
export function scenesSeen(page: Page): Promise<string[]> {
  return page.evaluate(() => [...((window as Watched).__djScenes ?? [])]);
}

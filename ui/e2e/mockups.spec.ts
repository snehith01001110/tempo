// Screenshots of every host UI mock-up (HU-08) at the room display's size and the control
// screen's, for the owner to judge (an agent cannot see). Kit build only; no engine needed.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens", "mockups");
const SCENES = [
  "solo",
  "reveal-candidates",
  "reveal-lock",
  "reveal-align",
  "reveal-plan",
  "reveal-hold",
  "mix",
  "settle",
  "idle",
  "analysing",
  "lost",
  "control",
];
const SIZES = [
  [1920, 1080],
  [1280, 720],
] as const;

test("every mock-up renders at both sizes", async ({ page }) => {
  test.setTimeout(180_000);
  mkdirSync(SHOTS, { recursive: true });
  // dj serve with no music serves the kit build's files.
  const engine = await startEngine({ home: workspace().home, port: 7985, ui: KIT_DIST });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  try {
    for (const [w, h] of SIZES) {
      await page.setViewportSize({ width: w, height: h });
      for (const scene of SCENES) {
        await page.goto("about:blank");
        await page.goto(`${engine.url}/#/mock/${scene}`);
        await expect(page.locator("#root")).not.toBeEmpty();
        await page.waitForTimeout(600);
        const path = join(SHOTS, `${scene}-${w}x${h}.png`);
        await page.screenshot({ path });
        if (w === 1920)
          await test.info().attach(`${scene}-${w}`, { path, contentType: "image/png" });
      }
    }
  } finally {
    await engine.stop();
  }
  expect(errors).toEqual([]);
});

// Every state of the show on frozen data (SH-11): the index's list, each at 1440 × 900, drawn
// with no page error (`screens/mockups/show-<state>.png`).
test("the mock-ups route shows every state of the show on frozen data", async ({ page }) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 7986, ui: KIT_DIST });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${engine.url}/#/mock`);
    const links = page.getByRole("list", { name: "States of the show" }).getByRole("link");
    await expect(links.first()).toBeVisible();
    const states = await links.evaluateAll((els) =>
      els.map((a) => ({ name: a.textContent ?? "", href: a.getAttribute("href") ?? "" })),
    );
    expect(states.length).toBeGreaterThan(60);
    for (const st of states) {
      await page.goto("about:blank");
      await page.goto(`${engine.url}/${st.href}`);
      await expect(page.locator("#root")).not.toBeEmpty();
      // A picture is drawn, or a still state stands in its place.
      if (!st.name.startsWith("still-"))
        await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, {
          timeout: 15_000,
        });
      await page.waitForTimeout(200);
      await page.screenshot({ path: join(SHOTS, `show-${st.name}.png`) });
    }
  } finally {
    await engine.stop();
  }
  expect(errors).toEqual([]);
});

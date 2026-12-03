// The set as a journey (SH-09): frozen frames of the strip at 5 and at 30 songs, at three
// sizes, with a tick hovered (its words), every segment wide enough to tell apart, and no text
// over text; then on the live console a played transition appears as a tick that names it.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const SIZES = [
  { width: 1280, height: 720 },
  { width: 1440, height: 900 },
  { width: 1728, height: 1117 },
] as const;

test("frozen frames of the journey at 5 and 30 songs; segments legible; no overlaps", async ({
  browser,
}) => {
  test.setTimeout(180_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8003, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  const widths: Record<string, number> = {};
  try {
    for (const size of SIZES) {
      const ctx = await browser.newContext({ viewport: size, colorScheme: "dark" });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => errors.push(e.message));
      for (const songs of [5, 30]) {
        await page.goto("about:blank");
        await page.goto(
          `${engine.url}/?story=blend&at=60&hold=1&hud=1&journey=${songs}#/mock/show`,
        );
        const strip = page.getByRole("group", { name: /^The set: / });
        await expect(strip).toBeVisible({ timeout: 15_000 });
        const ticks = strip.getByRole("button");
        await expect(ticks).toHaveCount(songs - 1);
        // The narrowest segment, in CSS pixels.
        widths[`${songs}-${size.width}`] = await strip.evaluate((el) =>
          Math.min(
            ...[...el.querySelectorAll("span[data-when]")].map(
              (s) => s.getBoundingClientRect().width,
            ),
          ),
        );
        const name = `journey-${songs}-${size.width}x${size.height}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = faults(await textBoxes(page), size.width, size.height);
        // Hover the tick before the playing song: it names the transition.
        const k = Math.round(((songs - 1) * 2) / 3) - 1;
        await ticks.nth(k).hover();
        await expect(page.getByText(/→ .* · .* · (rated good|rated bad|not rated)$/)).toBeVisible();
        await page.screenshot({ path: join(SHOTS, `${name}-hover.png`) });
        report[`${name}-hover`] = faults(await textBoxes(page), size.width, size.height);
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(
    join(OUT, "journey-frames.json"),
    `${JSON.stringify({ widths, report }, null, 2)}\n`,
  );
  for (const [k, w] of Object.entries(widths)) expect(w, k).toBeGreaterThan(30);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("on the live console a played transition becomes a tick that names it", async ({ page }) => {
  test.setTimeout(120_000);
  const engine = await startEngine({ ...workspace(), port: 8004, ui: DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${engine.url}/`);
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    const strip = page.getByRole("group", { name: /^The set: / });
    await expect(strip).toBeVisible();
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    await expect(strip).toHaveAccessibleName(/1 transitions? played/, { timeout: 60_000 });
    await expect(strip.getByLabel(/^house_124_am → .* · not rated$/)).toHaveCount(1, {
      timeout: 15_000,
    });
    await page.screenshot({ path: join(SHOTS, "journey-live-1440x900.png") });
  } finally {
    await engine.stop();
  }
});

// The display's frame budget (HU-21): the display and the control screen open on the fixture
// set through three transitions, at 1920 × 1080 and 3840 × 2160; draw time and frame interval
// per scene. Budget at 1080p: frame interval p95 ≤ 20 ms, draw time p95 ≤ 4 ms. The numbers go
// to test-results/perf.json for the acceptance record. Headless Chromium on this Mac: the
// real check is on the TV, with a real browser window (docs/ui/visual-checklist.md).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const OUT = join(import.meta.dirname, "..", "test-results");

const q = (v: number[], p: number) => {
  if (v.length === 0) return null;
  const s = [...v].sort((a, b) => a - b);
  return Number((s[Math.min(s.length - 1, Math.floor(p * s.length))] ?? 0).toFixed(2));
};

type Perf = { draws?: Record<string, number[]>; frames?: Record<string, number[]> };

test("the display stays within its frame budget", async ({ page, context }) => {
  test.setTimeout(400_000);
  const results: Record<string, unknown> = {};
  for (const [w, h, port] of [
    [1920, 1080, 7987],
    [3840, 2160, 7988],
  ] as const) {
    const engine = await startEngine({ ...workspace(), port, ui: DIST });
    try {
      await page.goto(`${engine.url}/`);
      await expect(page.getByText("Engine connection: live")).toBeVisible();
      await context.addInitScript(() => {
        (window as unknown as { __djPerf: object }).__djPerf = {};
      });
      const [display] = await Promise.all([
        context.waitForEvent("page"),
        page.getByRole("button", { name: "Open display" }).click(),
      ]);
      await display.setViewportSize({ width: w, height: h });
      await expect(display.locator("[data-scene]")).toHaveAttribute("data-scene", "solo", {
        timeout: 30_000,
      });
      for (let k = 0; k < 3; k++) {
        await page.waitForTimeout(4000);
        await page.getByRole("button", { name: "Skip" }).click();
        await page.waitForTimeout(500);
        await page.getByRole("button", { name: "Skip" }).click();
        await expect(display.locator("[data-scene]")).toHaveAttribute("data-scene", "mix", {
          timeout: 30_000,
        });
        await expect(display.locator("[data-scene]")).not.toHaveAttribute("data-scene", "mix", {
          timeout: 60_000,
        });
      }
      await display.waitForTimeout(3000);
      const perf =
        (await display.evaluate(() => (window as unknown as { __djPerf: Perf }).__djPerf)) ?? {};
      const scenes = new Set([...Object.keys(perf.draws ?? {}), ...Object.keys(perf.frames ?? {})]);
      const row: Record<string, unknown> = {};
      for (const sc of scenes) {
        const d = perf.draws?.[sc] ?? [];
        const f = perf.frames?.[sc] ?? [];
        row[sc] = {
          draws: d.length,
          draw_ms: { median: q(d, 0.5), p95: q(d, 0.95), worst: q(d, 1) },
          frame_ms: { median: q(f, 0.5), p95: q(f, 0.95), worst: q(f, 1) },
        };
      }
      const all = (k: "draws" | "frames") => Object.values(perf[k] ?? {}).flat();
      row.all = {
        draw_ms_p95: q(all("draws"), 0.95),
        frame_ms_p95: q(all("frames"), 0.95),
      };
      results[`${w}x${h}`] = row;
      await display.close();
    } finally {
      await engine.stop();
    }
  }
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, "perf.json"), `${JSON.stringify(results, null, 2)}\n`);
  process.stdout.write(`${JSON.stringify(results)}\n`);
  const hd = (results["1920x1080"] as { all: { draw_ms_p95: number; frame_ms_p95: number } }).all;
  // Shared CI machines cannot hold real time (see audio.spec.ts): there the numbers are a report.
  if (process.env.AUDIO_CHECK_ENFORCE === "0") {
    test
      .info()
      .annotations.push({ type: "frame budget (report only)", description: JSON.stringify(hd) });
    return;
  }
  expect(hd.draw_ms_p95).toBeLessThanOrEqual(4);
  expect(hd.frame_ms_p95).toBeLessThanOrEqual(20);
});

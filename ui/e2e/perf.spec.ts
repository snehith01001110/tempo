// The display's frame budget (HU-21): the display and the control screen open on the fixture
// set through three transitions, at 1920 × 1080 and 3840 × 2160; draw time and frame interval
// per scene. Budget at 1080p: frame interval p95 ≤ 20 ms, draw time p95 ≤ 4 ms. The numbers go
// to test-results/perf.json for the acceptance record. Headless Chromium on this Mac: the
// real check is on the TV, with a real browser window (docs/ui/visual-checklist.md).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { chromium, expect, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const OUT = join(import.meta.dirname, "..", "test-results");

const q = (v: number[], p: number) => {
  if (v.length === 0) return null;
  const s = [...v].sort((a, b) => a - b);
  return Number((s[Math.min(s.length - 1, Math.floor(p * s.length))] ?? 0).toFixed(2));
};

type Perf = { draws?: Record<string, number[]>; frames?: Record<string, number[]> };

// The browser on the DJ Mac draws the show's WebGL on the GPU; headless Chromium draws it in
// software (SwiftShader) unless told otherwise, which loads the CPU the engine renders on.
// On a Mac, ask for the GPU through Metal, as the show's own budget test does (ADR 0031).
test.use({ launchOptions: { args: process.platform === "darwin" ? ["--use-angle=metal"] : [] } });

test("the display stays within its frame budget", async ({ page, context }) => {
  test.setTimeout(400_000);
  const results: Record<string, unknown> = {};
  for (const [w, h, port] of [
    [1920, 1080, 7987],
    [3840, 2160, 7988],
  ] as const) {
    const engine = await startEngine({ ...workspace(), port, ui: DIST });
    try {
      await page.goto(engine.console());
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

// The show's frame budget (SH-03, `docs/m10/1-groundwork-performance.md`): the fixture story's
// bass-swap blend, played (not held) in a kit build at 1728 × 1117 CSS pixels with pixel ratio 2
// (3456 × 2234 device pixels), WebGL2 at full quality. Budget: draw time p95 ≤ 6 ms (describe,
// project and draw: the main thread's work per frame) and frame interval p95 ≤ 17.5 ms, with
// the governor never stepping down. Written to test-results/perf-show.json. Headless Chromium
// draws WebGL in software (SwiftShader) unless told otherwise; on a Mac this test asks for the
// real GPU through Metal, as the browser on the DJ Mac uses it, and records which it got.
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");

test("the show stays within its frame budget at 3456 × 2234", async ({ browser }) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ home: workspace().home, port: 7989, ui: KIT_DIST });
  const gpu =
    process.platform === "darwin" ? await chromium.launch({ args: ["--use-angle=metal"] }) : null;
  try {
    const ctx = await (gpu ?? browser).newContext({
      viewport: { width: 1728, height: 1117 },
      deviceScaleFactor: 2,
      colorScheme: "dark",
    });
    await ctx.addInitScript(() => {
      (window as unknown as { __djPerf: object }).__djPerf = {};
    });
    const page = await ctx.newPage();
    // Six seconds before the blend, through all 16 bars of it, with the console's words and
    // panels over it (the Up next card, the mix panel moving its now ten times a second).
    await page.goto(
      `${engine.url}/?story=blend&at=133&renderer=webgl&hud=1&console=1&moments=1#/mock/show`,
    );
    await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "webgl");
    await page.waitForTimeout(36_000);
    const perf =
      (await page.evaluate(() => (window as unknown as { __djPerf: Perf }).__djPerf)) ?? {};
    const level = await page.locator("[data-level]").getAttribute("data-level");
    const gl = await page.evaluate(() => {
      const c = document.createElement("canvas").getContext("webgl2");
      const e = c?.getExtension("WEBGL_debug_renderer_info");
      return e && c ? String(c.getParameter(e.UNMASKED_RENDERER_WEBGL)) : null;
    });
    const d = perf.draws?.show ?? [];
    const f = perf.frames?.show ?? [];
    const row = {
      size: "3456x2234",
      draws: d.length,
      draw_ms: { median: q(d, 0.5), p95: q(d, 0.95), worst: q(d, 1) },
      frame_ms: { median: q(f, 0.5), p95: q(f, 0.95), worst: q(f, 1) },
      level,
      gl,
    };
    mkdirSync(OUT, { recursive: true });
    writeFileSync(join(OUT, "perf-show.json"), `${JSON.stringify(row, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(row)}\n`);
    await ctx.close();
    if (process.env.AUDIO_CHECK_ENFORCE === "0") {
      test
        .info()
        .annotations.push({ type: "show budget (report only)", description: JSON.stringify(row) });
      return;
    }
    expect(level).toBe("full");
    expect(row.draw_ms.p95 ?? 99).toBeLessThanOrEqual(6);
    expect(row.frame_ms.p95 ?? 99).toBeLessThanOrEqual(17.5);
  } finally {
    await gpu?.close();
    await engine.stop();
  }
});

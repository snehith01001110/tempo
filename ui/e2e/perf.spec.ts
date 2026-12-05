// The display's frame budget (HU-21): the display and the control screen open on the fixture
// set through three transitions, at 1920 × 1080 and 3840 × 2160; draw time and frame interval
// per scene. Budget at 1080p: frame interval p95 ≤ 20 ms, draw time p95 ≤ 4 ms. The numbers go
// to test-results/perf.json for the acceptance record. Headless Chromium on this Mac: the
// real check is on the TV, with a real browser window (docs/ui/visual-checklist.md).
import { mkdirSync, writeFileSync } from "node:fs";
import { loadavg } from "node:os";
import { join } from "node:path";
import { chromium, expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { scenesSeen, watchScenes } from "./scenes.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const OUT = join(import.meta.dirname, "..", "test-results");

const q = (v: number[], p: number) => {
  if (v.length === 0) return null;
  const s = [...v].sort((a, b) => a - b);
  return Number((s[Math.min(s.length - 1, Math.floor(p * s.length))] ?? 0).toFixed(2));
};

type Perf = { draws?: Record<string, number[]>; frames?: Record<string, number[]> };

// Chromium draws the show on the GPU through Metal on a Mac (playwright.config.ts).

/** The governor's levels, best first (`src/show/governor.ts`). */
const LEVELS = ["full", "bloom-quarter", "ratio-1.5", "ratio-1", "30-fps", "canvas"];

/** An init script: the page keeps the governor's worst level while it runs (every 100 ms). */
function keepWorstLevel() {
  const w = window as unknown as { __djShow?: { level: number }; __djWorst?: number };
  w.__djWorst = 0;
  setInterval(() => {
    const l = w.__djShow?.level;
    if (l !== undefined && l > (w.__djWorst ?? 0)) w.__djWorst = l;
  }, 100);
}

/** What drew the show: its renderer, the governor's level now and its worst, the GL device. */
async function shown(p: Page) {
  const r = await p.evaluate(() => {
    const w = window as unknown as {
      __djShow?: { renderer: string };
      __djWorst?: number;
    };
    const c = document.createElement("canvas").getContext("webgl2");
    const e = c?.getExtension("WEBGL_debug_renderer_info");
    return {
      renderer: w.__djShow?.renderer ?? null,
      level: document.querySelector("[data-level]")?.getAttribute("data-level") ?? null,
      worst: w.__djWorst ?? null,
      gl: e && c ? String(c.getParameter(e.UNMASKED_RENDERER_WEBGL)) : null,
    };
  });
  return { ...r, worst: r.worst === null ? null : (LEVELS[r.worst] ?? String(r.worst)) };
}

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
      await context.addInitScript(keepWorstLevel);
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
        // Every scene the display shows is recorded: the mix after "sooner" can be two
        // seconds long (scenes.ts).
        await watchScenes(display);
        await page.getByRole("button", { name: "Skip" }).click();
        await page.waitForTimeout(500);
        await page.getByRole("button", { name: "Skip" }).click();
        await expect
          .poll(async () => (await scenesSeen(display)).includes("mix"), { timeout: 30_000 })
          .toBe(true);
        await expect(display.locator("[data-scene]")).not.toHaveAttribute("data-scene", "mix", {
          timeout: 60_000,
        });
      }
      await display.waitForTimeout(3000);
      const perf =
        (await display.evaluate(() => (window as unknown as { __djPerf: Perf }).__djPerf)) ?? {};
      // What drew it: the renderer, the governor's level now and its lowest, the GL device.
      const drawn = await shown(display);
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
        ...drawn,
        load: loadavg().map((l) => Number(l.toFixed(1))),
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
    await ctx.addInitScript(keepWorstLevel);
    const page = await ctx.newPage();
    const load0 = loadavg();
    // Six seconds before the blend, through all 16 bars of it, with the console's words and
    // panels over it (the Up next card, the mix panel moving its now ten times a second).
    await page.goto(
      `${engine.url}/?story=blend&at=133&renderer=webgl&hud=1&console=1&moments=1#/mock/show`,
    );
    await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "webgl");
    await page.waitForTimeout(36_000);
    const perf =
      (await page.evaluate(() => (window as unknown as { __djPerf: Perf }).__djPerf)) ?? {};
    const d = perf.draws?.show ?? [];
    const f = perf.frames?.show ?? [];
    const row = {
      size: "3456x2234",
      draws: d.length,
      draw_ms: { median: q(d, 0.5), p95: q(d, 0.95), worst: q(d, 1) },
      frame_ms: { median: q(f, 0.5), p95: q(f, 0.95), worst: q(f, 1) },
      ...(await shown(page)),
      load_before: load0.map((l) => Number(l.toFixed(1))),
      load_after: loadavg().map((l) => Number(l.toFixed(1))),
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
    expect(row.level).toBe("full");
    expect(row.worst).toBe("full");
    expect(row.draw_ms.p95 ?? 99).toBeLessThanOrEqual(6);
    expect(row.frame_ms.p95 ?? 99).toBeLessThanOrEqual(17.5);
  } finally {
    await gpu?.close();
    await engine.stop();
  }
});

// The show through three transitions (SH-11): the console, which is the show, on the live
// engine at 1728 × 1117 CSS pixels with pixel ratio 2 (3456 × 2234 device pixels), WebGL at
// full quality, the GPU through Metal on a Mac; three skips, each played through. The same
// budget as above, over every frame from the page's load to the third transition's end, and the
// governor never steps down (its worst level, kept every 100 ms, stays full). Written to
// test-results/perf-show-live.json with the load averages.
test("the show stays within its frame budget through three transitions at 3456 × 2234", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  const engine = await startEngine({ ...workspace(), port: 7995, ui: DIST });
  const gpu =
    process.platform === "darwin" ? await chromium.launch({ args: ["--use-angle=metal"] }) : null;
  const status = async () =>
    (await (
      await fetch(`${engine.url}/v1/status`, {
        headers: { Authorization: `Bearer ${engine.token}` },
      })
    ).json()) as { transition: unknown | null; playing: { track: { id: string } } | null };
  try {
    const ctx = await (gpu ?? browser).newContext({
      viewport: { width: 1728, height: 1117 },
      deviceScaleFactor: 2,
      colorScheme: "dark",
    });
    await ctx.addInitScript(() => {
      (window as unknown as { __djPerf: object }).__djPerf = {};
    });
    await ctx.addInitScript(keepWorstLevel);
    const page = await ctx.newPage();
    const load0 = loadavg();
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "webgl");
    const played: number[] = [];
    for (let k = 0; k < 3; k++) {
      await page.waitForTimeout(4000);
      const skip = page.getByRole("button", { name: "Skip", exact: true });
      const before = (await status()).playing?.track.id;
      const from = Date.now();
      await skip.click();
      await page.waitForTimeout(500);
      await skip.click();
      // Played through: another song plays and no transition runs (a sooner one can be shorter
      // than a poll's interval, so the song is what is watched).
      await expect
        .poll(
          async () => {
            const st = await status();
            return st.transition === null && st.playing?.track.id !== before;
          },
          { timeout: 90_000, intervals: [250] },
        )
        .toBe(true);
      played.push((Date.now() - from) / 1000);
    }
    await page.waitForTimeout(2000);
    const perf =
      (await page.evaluate(() => (window as unknown as { __djPerf: Perf }).__djPerf)) ?? {};
    const d = perf.draws?.show ?? [];
    const f = perf.frames?.show ?? [];
    const row = {
      size: "3456x2234",
      skip_to_next_song_s: played.map((s) => Number(s.toFixed(1))),
      draws: d.length,
      draw_ms: { median: q(d, 0.5), p95: q(d, 0.95), worst: q(d, 1) },
      frame_ms: { median: q(f, 0.5), p95: q(f, 0.95), worst: q(f, 1) },
      ...(await shown(page)),
      load_before: load0.map((l) => Number(l.toFixed(1))),
      load_after: loadavg().map((l) => Number(l.toFixed(1))),
    };
    mkdirSync(OUT, { recursive: true });
    writeFileSync(join(OUT, "perf-show-live.json"), `${JSON.stringify(row, null, 2)}\n`);
    process.stdout.write(`${JSON.stringify(row)}\n`);
    await ctx.close();
    if (process.env.AUDIO_CHECK_ENFORCE === "0") {
      test.info().annotations.push({
        type: "show budget, live (report only)",
        description: JSON.stringify(row),
      });
      return;
    }
    expect(row.renderer).toBe("webgl");
    expect(row.worst).toBe("full");
    expect(row.draw_ms.p95 ?? 99).toBeLessThanOrEqual(6);
    expect(row.frame_ms.p95 ?? 99).toBeLessThanOrEqual(17.5);
  } finally {
    await gpu?.close();
    await engine.stop();
  }
});

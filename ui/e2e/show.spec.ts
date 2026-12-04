// The show's look book and its measurable checks (SH-03), on the fixture set in a kit build
// (`#/mock/show`, no engine state needed). Frozen frames (`?at=…&hold=1`) of each moment, at
// 1440 × 900 and at 1728 × 1117 with pixel ratio 2, with each renderer, go to
// `test-results/screens/show/` for a person (and an agent that cannot see) to look at. Then:
// how much of a loud frame is lit, that the pulse stays in its box, that every governor level
// still draws, and that a lost WebGL context falls back to Canvas 2D.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type Browser, expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { type Image, luma, readPng } from "./png.ts";

const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const SIZES = [
  { width: 1440, height: 900, ratio: 1 },
  { width: 1728, height: 1117, ratio: 2 },
] as const;
const RENDERERS = ["webgl", "canvas"] as const;

// Frozen frames compared pixel for pixel (the pulse check) need a rasterizer that draws the
// same frame the same way twice: Chromium's software one, not the GPU the other specs use
// (playwright.config.ts). On CI's paravirtual GPU two loads of one frozen frame once differed
// in 404 pixels with nothing changed. No engine plays here, so the CPU it costs takes nothing
// from the audio.
test.use({ launchOptions: { args: [] } });

type Frames = { frames: { name: string; story: string; at: number }[]; bar: number };

/**
 * Share of pixels brighter than their row's background (the row's median) by more than 12 of
 * 255 levels (about 5 % of full scale; a step in the dark is visible well below that).
 */
function litShare(img: Image): number {
  let lit = 0;
  const row = new Float64Array(img.width);
  for (let y = 0; y < img.height; y++) {
    for (let x = 0; x < img.width; x++) row[x] = luma(img, y * img.width + x);
    const median = [...row].sort((a, b) => a - b)[img.width >> 1] ?? 0;
    for (let x = 0; x < img.width; x++) if ((row[x] ?? 0) > median + 12) lit++;
  }
  return lit / (img.width * img.height);
}

async function open(page: Page, url: string, query: string) {
  await page.goto("about:blank");
  await page.goto(`${url}/${query}#/mock/show`);
  await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, { timeout: 15_000 });
  await page.waitForTimeout(150);
}

async function frames(page: Page, url: string): Promise<Frames> {
  await open(page, url, "?at=1&hold=1");
  return page.evaluate(() => (window as unknown as { __djLookbook: Frames }).__djLookbook);
}

async function newPage(browser: Browser, size: (typeof SIZES)[number], errors: string[]) {
  const ctx = await browser.newContext({
    viewport: { width: size.width, height: size.height },
    deviceScaleFactor: size.ratio,
    colorScheme: "dark",
  });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  return { ctx, page };
}

test("the look book: every moment, both sizes, both renderers; a loud frame is lit, not a wall", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 7992, ui: KIT_DIST });
  const errors: string[] = [];
  const lit: Record<string, number> = {};
  try {
    for (const size of SIZES) {
      const { ctx, page } = await newPage(browser, size, errors);
      const book = await frames(page, engine.url);
      for (const renderer of RENDERERS) {
        for (const f of book.frames) {
          await open(page, engine.url, `?story=${f.story}&at=${f.at}&hold=1&renderer=${renderer}`);
          await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", renderer);
          const path = join(SHOTS, `${f.name}-${renderer}-${size.width}x${size.height}.png`);
          const png = await page.screenshot({ path });
          const share = litShare(readPng(png));
          lit[`${f.name}-${renderer}-${size.width}`] = Number(share.toFixed(4));
          // Never a blank or mostly empty canvas.
          expect(share, `${f.name} ${renderer} ${size.width}`).toBeGreaterThan(0.02);
        }
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  mkdirSync(OUT, { recursive: true });
  writeFileSync(join(OUT, "show-lookbook.json"), `${JSON.stringify({ lit }, null, 2)}\n`);
  // A loud passage: lit, not empty and not a wall of light, with each renderer at each size.
  for (const [k, share] of Object.entries(lit)) {
    if (!k.startsWith("loud-hook")) continue;
    expect(share, k).toBeGreaterThanOrEqual(0.08);
    expect(share, k).toBeLessThanOrEqual(0.45);
  }
  expect(errors).toEqual([]);
});

/** Pixels that differ between two images outside and inside a box (CSS px × ratio). */
function diff(
  a: Image,
  b: Image,
  box: { x: number; y: number; w: number; h: number },
  ratio: number,
) {
  let outside = 0;
  let inside = 0;
  for (let y = 0; y < a.height; y++) {
    for (let x = 0; x < a.width; x++) {
      const i = (y * a.width + x) * 4;
      const d = Math.max(
        Math.abs((a.data[i] ?? 0) - (b.data[i] ?? 0)),
        Math.abs((a.data[i + 1] ?? 0) - (b.data[i + 1] ?? 0)),
        Math.abs((a.data[i + 2] ?? 0) - (b.data[i + 2] ?? 0)),
      );
      if (d === 0) continue;
      const cx = x / ratio;
      const cy = y / ratio;
      const within =
        cx >= box.x - 1 && cx <= box.x + box.w + 1 && cy >= box.y - 1 && cy <= box.y + box.h + 1;
      if (within) inside++;
      else outside++;
    }
  }
  return { outside, inside };
}

test("the pulse stays inside its box: nothing else changes with the beat", async ({ browser }) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ home: workspace().home, port: 7993, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, unknown> = {};
  try {
    for (const size of SIZES) {
      const { ctx, page } = await newPage(browser, size, errors);
      const book = await frames(page, engine.url);
      for (const renderer of RENDERERS) {
        for (const dt of [0, 0.09]) {
          const at = book.bar + dt;
          const q = `?story=blend&at=${at}&hold=1&renderer=${renderer}`;
          await open(page, engine.url, q);
          const box = await page.evaluate(() => window.__djShow?.frame?.pulse);
          if (!box) throw new Error("no pulse");
          expect(box.w).toBeLessThanOrEqual(300);
          expect(box.h).toBeLessThanOrEqual(120);
          const on = readPng(await page.screenshot());
          await open(page, engine.url, `${q}&pulse=0`);
          const off = readPng(await page.screenshot());
          const d = diff(on, off, box, size.ratio);
          report[`${renderer}-${size.width}-${dt}`] = { box, ...d };
          expect(d.outside, `${renderer} ${size.width} +${dt}s`).toBe(0);
          if (dt === 0) expect(d.inside).toBeGreaterThan(0);
        }
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "show-pulse.json"), `${JSON.stringify(report, null, 2)}\n`);
  expect(errors).toEqual([]);
});

test("every governor level keeps the picture drawn; a lost WebGL context falls back to Canvas 2D", async ({
  browser,
}) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ home: workspace().home, port: 7994, ui: KIT_DIST });
  const errors: string[] = [];
  const levels: Record<string, number> = {};
  try {
    const { ctx, page } = await newPage(browser, SIZES[0], errors);
    // Running, not held: the frame loop and the governor are live.
    await open(page, engine.url, "?story=blend&at=60&renderer=webgl");
    const names = ["full", "bloom-quarter", "ratio-1.5", "ratio-1", "30-fps", "canvas"];
    for (const [k, name] of names.entries()) {
      await page.evaluate((l) => window.__djShow?.force(l), k);
      await expect(page.locator("[data-level]")).toHaveAttribute("data-level", name);
      await page.waitForTimeout(500);
      const share = litShare(readPng(await page.screenshot()));
      levels[name] = Number(share.toFixed(4));
      expect(share, name).toBeGreaterThan(0.02);
    }
    // A fresh page on WebGL, then its context is lost.
    await open(page, engine.url, "?story=blend&at=60&renderer=webgl");
    await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "webgl");
    await page.evaluate(() => {
      const gl = document.querySelector("canvas")?.getContext("webgl2");
      gl?.getExtension("WEBGL_lose_context")?.loseContext();
    });
    await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "canvas");
    await page.waitForTimeout(500);
    const after = litShare(
      readPng(await page.screenshot({ path: join(SHOTS, "after-context-loss.png") })),
    );
    levels["after-context-loss"] = Number(after.toFixed(4));
    expect(after).toBeGreaterThan(0.02);
    await ctx.close();
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "show-governor.json"), `${JSON.stringify(levels, null, 2)}\n`);
  expect(errors).toEqual([]);
});

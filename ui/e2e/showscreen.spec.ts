// The show as the console's screen (SH-04): frozen frames of a song at three points and of
// every still state, from the kit's `#/mock/show` on the fixture set, for a person (and an
// agent that cannot see) to look at; and a check that no two pieces of text overlap, nor run
// out of the window, at 1280 × 720, 1440 × 900 and 1728 × 1117, on those frames and on the
// live console served by `dj serve`.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type Browser, expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const SIZES = [
  { width: 1280, height: 720 },
  { width: 1440, height: 900 },
  { width: 1728, height: 1117 },
] as const;

type Frames = { frames: { name: string; story: string; at: number }[]; bar: number };

interface TextBox {
  text: string;
  /** Which text node (boxes of one node never count against each other). */
  node: number;
  /** Words that travel with the terrain (they may be partly outside the window). */
  travels: boolean;
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Every visible piece of text on the page, as the boxes its glyphs take. */
async function textBoxes(page: Page): Promise<TextBox[]> {
  return page.evaluate(() => {
    const out: TextBox[] = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    let node = 0;
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const text = n.textContent?.trim() ?? "";
      const el = n.parentElement;
      if (!text || !el || el.closest(".visually-hidden")) continue;
      let opacity = 1;
      let hidden = false;
      for (let e: Element | null = el; e; e = e.parentElement) {
        const cs = getComputedStyle(e);
        if (cs.display === "none" || cs.visibility === "hidden") hidden = true;
        opacity *= Number(cs.opacity);
      }
      if (hidden || opacity < 0.05) continue;
      const travels = el.closest("[aria-hidden='true']") !== null;
      // What an ancestor clips (an ellipsis, a scrolling panel) is not drawn.
      let clip = { x0: -1e9, y0: -1e9, x1: 1e9, y1: 1e9 };
      for (let e: Element | null = el; e; e = e.parentElement) {
        if (getComputedStyle(e).overflow === "visible") continue;
        const b = e.getBoundingClientRect();
        clip = {
          x0: Math.max(clip.x0, b.left),
          y0: Math.max(clip.y0, b.top),
          x1: Math.min(clip.x1, b.right),
          y1: Math.min(clip.y1, b.bottom),
        };
      }
      const range = document.createRange();
      range.selectNodeContents(n);
      node += 1;
      for (const raw of range.getClientRects()) {
        const x0 = Math.max(raw.left, clip.x0);
        const y0 = Math.max(raw.top, clip.y0);
        const r = {
          x: x0,
          y: y0,
          width: Math.min(raw.right, clip.x1) - x0,
          height: Math.min(raw.bottom, clip.y1) - y0,
        };
        if (r.width < 1 || r.height < 1) continue;
        out.push({
          text: text.slice(0, 40),
          node,
          travels,
          x: r.x,
          y: r.y,
          w: r.width,
          h: r.height,
        });
      }
    }
    return out;
  });
}

/** Pairs of text that overlap by more than a pixel each way, and text outside the window. */
function faults(boxes: TextBox[], width: number, height: number): string[] {
  const out: string[] = [];
  const tol = 1.5;
  for (let i = 0; i < boxes.length; i++) {
    const a = boxes[i];
    if (!a) continue;
    // Partly outside the window: clipped text. (Wholly outside is meant: a skip link waiting
    // for focus.)
    const inside = a.x + a.w > 0 && a.y + a.h > 0 && a.x < width && a.y < height;
    if (
      !a.travels &&
      inside &&
      (a.x < -tol || a.y < -tol || a.x + a.w > width + tol || a.y + a.h > height + tol)
    )
      out.push(`outside the window: "${a.text}"`);
    for (let j = i + 1; j < boxes.length; j++) {
      const b = boxes[j];
      if (!b || a.node === b.node) continue;
      const ox = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x);
      const oy = Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y);
      if (ox > tol && oy > tol) out.push(`"${a.text}" over "${b.text}"`);
    }
  }
  return out;
}

async function open(page: Page, url: string, query: string) {
  await page.goto("about:blank");
  await page.goto(`${url}/${query}#/mock/show`);
  await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, { timeout: 15_000 });
  await page.waitForTimeout(250);
}

async function newPage(
  browser: Browser,
  size: { width: number; height: number },
  errors: string[],
) {
  const ctx = await browser.newContext({ viewport: size, colorScheme: "dark" });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => errors.push(e.message));
  return { ctx, page };
}

const STILLS = ["empty", "analysing", "ready", "failed", "stopped", "lost"] as const;

test("the show's frozen frames: a song at three points and every still state; no text overlaps", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 7995, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const { ctx, page } = await newPage(browser, size, errors);
      await open(page, engine.url, "?at=1&hold=1");
      const book = await page.evaluate(
        () => (window as unknown as { __djLookbook: Frames }).__djLookbook,
      );
      const at = (name: string) => book.frames.find((f) => f.name === name)?.at ?? 0;
      const points = [
        { name: "song-intro", at: at("quiet-intro") },
        { name: "song-hook", at: at("loud-hook") },
        { name: "song-before-gate", at: at("before-gate") },
      ];
      const tag = `${size.width}x${size.height}`;
      for (const p of points) {
        for (const tags of [false, true]) {
          await open(
            page,
            engine.url,
            `?story=blend&at=${p.at}&hold=1&hud=1${tags ? "&tags=1" : ""}`,
          );
          await expect(page.getByRole("region", { name: "Now playing" })).toBeVisible();
          await expect(
            page.getByRole("progressbar", { name: "Position in the track" }),
          ).toBeVisible();
          const name = `hud-${p.name}${tags ? "-tagged" : ""}-${tag}`;
          await page.screenshot({ path: join(SHOTS, `${name}.png`) });
          report[name] = faults(await textBoxes(page), size.width, size.height);
        }
      }
      for (const state of STILLS) {
        await open(page, engine.url, `?story=blend&at=${at("loud-hook")}&hold=1&state=${state}`);
        const name = `still-${state}-${tag}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = faults(await textBoxes(page), size.width, size.height);
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "show-overlap.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("the live console: no text overlaps at three sizes", async ({ browser }) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ ...workspace(), port: 7996, ui: DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const { ctx, page } = await newPage(browser, size, errors);
      await page.goto(`${engine.url}/`);
      await expect(page.getByText("Engine connection: live")).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Now playing" }).getByRole("heading", { level: 3 }),
      ).toHaveText("house_124_am");
      await page.waitForTimeout(1500);
      const name = `console-${size.width}x${size.height}`;
      await page.screenshot({ path: join(SHOTS, `${name}.png`) });
      report[name] = faults(await textBoxes(page), size.width, size.height);
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "show-overlap-live.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

// SH-05: frozen frames of each moment and of five points through a bass-swap blend, an
// echo-out and a cut, with the words over them; no text overlaps in any of them.
test("the mix: frames of each moment and five points through three transitions", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 7997, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    const size = { width: 1440, height: 900 };
    const { ctx, page } = await newPage(browser, size, errors);
    await open(page, engine.url, "?at=1&hold=1");
    const book = await page.evaluate(
      () =>
        (
          window as unknown as {
            __djLookbook: Frames & { mix: { name: string; story: string; at: number }[] };
          }
        ).__djLookbook,
    );
    const start = (book.frames.find((f) => f.name === "before-gate")?.at ?? 0) + 10;
    const since = start - 40;
    const moments = [
      { name: "tiles-rise", q: `story=blend&at=${since + 1}` },
      { name: "tiles-choose", q: `story=blend&at=${since + 3}` },
      { name: "tiles-stay", q: `story=blend&at=${since + 5}` },
      { name: "tiles-for-what-follows", q: `story=blend&at=${since + 5}&rank=1` },
      { name: "tiles-request", q: `story=blend&at=${since + 3}&cause=request` },
      { name: "why", q: `story=blend&at=${start - 17}` },
      { name: "skip", q: `story=blend&at=${start - 10}&skip=1&cause=skip` },
      { name: "mixing", q: `story=blend&at=${start + 12}` },
      {
        name: "landing",
        q: `story=cut&at=${(book.mix.find((f) => f.name === "cut-on")?.at ?? 0).toFixed(3)}`,
      },
      { name: "chip", q: `story=blend&at=${start + 33}` },
    ];
    const frames = [
      ...moments.map((m) => ({ name: `moment-${m.name}`, q: m.q })),
      ...book.mix.map((f) => ({
        name: `mix-${f.name}`,
        q: `story=${f.story}&at=${f.at.toFixed(3)}`,
      })),
    ];
    for (const f of frames) {
      await open(page, engine.url, `?${f.q}&hold=1&hud=1&moments=1`);
      await page.screenshot({ path: join(SHOTS, `${f.name}-1440x900.png`) });
      report[f.name] = faults(await textBoxes(page), size.width, size.height);
    }
    // The skip's caption and the gate's countdown are words a test can read.
    await open(
      page,
      engine.url,
      `?story=blend&at=${start - 10}&skip=1&cause=skip&hold=1&hud=1&moments=1`,
    );
    await expect(page.locator("[data-caption='skip']")).toContainText("Skipping");
    await expect(page.locator("[data-kind='gate']")).toHaveText(/^Skipping · .* · in 0:10$/);
    await ctx.close();
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "show-overlap-mix.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("the live console: a skip's caption, and the gate counting down to it", async ({ page }) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ ...workspace(), port: 7998, ui: DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${engine.url}/`);
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    const caption = page.locator("[data-caption='skip']");
    await expect(caption).toContainText(/Skipping( sooner)? · .* in \d:\d\d/, { timeout: 30_000 });
    const gate = page.locator("[data-kind='gate']");
    await expect(gate).toHaveText(/^Skipping · .* · in \d:\d\d$/, { timeout: 30_000 });
    await page.screenshot({ path: join(SHOTS, "live-skip-1440x900.png") });
    await expect(page.locator("[data-caption='mixing']")).toBeVisible({ timeout: 60_000 });
    await page.screenshot({ path: join(SHOTS, "live-mixing-1440x900.png") });
  } finally {
    await engine.stop();
  }
});

// The show as the console's screen (SH-04): frozen frames of a song at three points and of
// every still state, from the kit's `#/mock/show` on the fixture set, for a person (and an
// agent that cannot see) to look at; and a check that no two pieces of text overlap, nor run
// out of the window, at 1280 × 720, 1440 × 900 and 1728 × 1117, on those frames and on the
// live console served by `dj serve`.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { type Browser, expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes, truncated } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const RESULTS = join(import.meta.dirname, "..", "test-results");
// WebKit's run (RL-06) writes beside Chromium's, in a folder of its own.
const forProject = (dir: string) =>
  test.info().project.name === "chromium" ? dir : join(dir, test.info().project.name);
const OUT_DIR = () => forProject(RESULTS);
const SHOTS_DIR = () => forProject(join(RESULTS, "screens", "show"));
const SIZES = [
  { width: 1280, height: 720 },
  { width: 1440, height: 900 },
  { width: 1728, height: 1117 },
] as const;

type Frames = { frames: { name: string; story: string; at: number }[]; bar: number };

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
  const SHOTS = SHOTS_DIR();
  const OUT = OUT_DIR();
  mkdirSync(SHOTS, { recursive: true });
  mkdirSync(OUT, { recursive: true });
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
  const SHOTS = SHOTS_DIR();
  const OUT = OUT_DIR();
  mkdirSync(SHOTS, { recursive: true });
  mkdirSync(OUT, { recursive: true });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const { ctx, page } = await newPage(browser, size, errors);
      await page.goto(engine.console());
      await expect(page.getByText("Engine connection: live")).toBeVisible();
      await expect(
        page.getByRole("region", { name: "Now playing" }).getByRole("heading", { level: 3 }),
      ).toHaveText("house_124_am");
      await page.waitForTimeout(1500);
      const name = `console-${size.width}x${size.height}`;
      // The Next panel shows with the controls; every name in it is read whole.
      await page.mouse.move(size.width / 2, size.height / 2);
      await expect(page.locator("#show-next-panel")).toBeVisible();
      await page.screenshot({ path: join(SHOTS, `${name}.png`) });
      await page.locator("#show-next-panel").screenshot({ path: join(SHOTS, `next-${name}.png`) });
      report[name] = [
        ...faults(await textBoxes(page), size.width, size.height),
        ...(await truncated(page, "#show-next-panel")),
      ];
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
  const SHOTS = SHOTS_DIR();
  const OUT = OUT_DIR();
  mkdirSync(SHOTS, { recursive: true });
  mkdirSync(OUT, { recursive: true });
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
  const SHOTS = SHOTS_DIR();
  mkdirSync(SHOTS, { recursive: true });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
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

// The inspector (SH-07): frozen frames with it open at 1440 × 900 (next and played; auditioned
// and repaired, SH-10) with no
// text over text; on the live console it opens with I, from the gate, the caption and the
// set log, by keyboard alone, and opening and closing it never restarts the show (the frames
// drawn and the scene time only go forward).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");

test("frozen frames with the inspector open: no text overlaps", async ({ browser }) => {
  test.setTimeout(120_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8005, ui: KIT_DIST });
  const report: Record<string, string[]> = {};
  const errors: string[] = [];
  try {
    for (const size of [
      { width: 1440, height: 900 },
      { width: 1280, height: 720 },
    ]) {
      const ctx = await browser.newContext({ viewport: size, colorScheme: "dark" });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => errors.push(e.message));
      for (const [name, query] of [
        ["next", "story=blend&at=60&hold=1&moments=1&inspect=next"],
        ["played", "story=echo&at=150&hold=1&moments=1&inspect=played"],
        // SH-10 (TX-04): the recorded audition's column, and the repair line.
        ["auditioned", "story=echo&at=150&hold=1&moments=1&inspect=auditioned"],
        ["repaired", "story=blend&at=60&hold=1&moments=1&inspect=repaired"],
      ] as const) {
        await page.goto("about:blank");
        await page.goto(`${engine.url}/?${query}#/mock/show`);
        const panel = page.getByRole("complementary", { name: /→/ });
        await expect(panel).toBeVisible({ timeout: 15_000 });
        await expect(panel.getByRole("region")).toHaveCount(5);
        const expected = panel.getByRole("region", {
          name: "What was expected, and what happened",
        });
        await expect(expected.getByRole("columnheader", { name: "Auditioned" })).toBeVisible();
        if (name === "auditioned")
          await expect(expected).toContainText(
            "passed as planned (1 render). Measured by its audition",
          );
        if (name === "repaired")
          await expect(expected).toContainText(
            "Repaired: the first pick failed (vocal cut mid-line)",
          );
        // Once it has slid in.
        await panel.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
        const file = `inspector-${name}-${size.width}x${size.height}`;
        await page.screenshot({ path: join(SHOTS, `${file}.png`) });
        report[file] = faults(await textBoxes(page, true), size.width, size.height);
        // The whole panel, scrolled through.
        await panel.evaluate((el) => el.querySelector(":scope > div")?.scrollTo(0, 1e6));
        await page.screenshot({ path: join(SHOTS, `${file}-end.png`) });
        report[`${file}-end`] = faults(await textBoxes(page, true), size.width, size.height);
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "inspector-frames.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

/** Frames drawn and the scene time now. */
const showClock = (page: Page) =>
  page.evaluate(() => {
    const h = (window as unknown as { __djShow?: { frames: number; scene: { t: number } | null } })
      .__djShow;
    return { frames: h?.frames ?? 0, t: h?.scene?.t ?? 0 };
  });

test("live: I, the gate, the caption and the set log open it; the show never restarts", async ({
  page,
}) => {
  test.setTimeout(150_000);
  const engine = await startEngine({ ...workspace(), port: 8006, ui: DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect.poll(async () => (await showClock(page)).frames).toBeGreaterThan(10);
    const panel = page.getByRole("complementary", { name: /→|Inspector/ });

    // I opens it on the next transition, with the focus in it; the show runs on beside it.
    const before = await showClock(page);
    await page.keyboard.press("i");
    await expect(panel).toBeVisible();
    await expect(panel).toBeFocused();
    await expect(panel.getByRole("region", { name: "Why this song" })).toBeVisible({
      timeout: 15_000,
    });
    await page.waitForTimeout(1000);
    const open = await showClock(page);
    expect(open.frames).toBeGreaterThan(before.frames);
    expect(open.t).toBeGreaterThan(before.t);
    await page.screenshot({ path: join(SHOTS, "inspector-live-1440x900.png") });
    // Keyboard alone: Tab reaches its Close, Enter closes it.
    let reached = false;
    for (let i = 0; i < 30 && !reached; i++) {
      await page.keyboard.press("Tab");
      reached = await panel
        .getByRole("button", { name: /^Close/ })
        .evaluate((el) => el === document.activeElement);
    }
    expect(reached).toBe(true);
    await page.keyboard.press("Enter");
    await expect(panel).toBeHidden();
    await page.waitForTimeout(500);
    const closed = await showClock(page);
    expect(closed.frames).toBeGreaterThan(open.frames);
    expect(closed.t).toBeGreaterThan(open.t);

    // A skip: the gate comes into view counting down to it, and the caption says so; a
    // click on either opens the inspector.
    await page.getByRole("button", { name: "Skip", exact: true }).click();
    const gateAt = () =>
      page.evaluate(() => {
        const f = (
          window as unknown as {
            __djShow?: { frame: { gate: { x0: number; x1: number; y: number } | null } | null };
          }
        ).__djShow?.frame?.gate;
        return f ? { x: (f.x0 + f.x1) / 2, y: f.y - 4 } : null;
      });
    // A skip leaves within a minute and the gate stands in the show from 28 s ahead
    // (AHEAD_S): up to 32 s after the press (on CI one landed 43 s away), with room for load.
    await expect.poll(gateAt, { timeout: 60_000 }).not.toBeNull();
    const gate = await gateAt();
    if (gate) await page.mouse.click(gate.x, gate.y);
    await expect(panel).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();
    const caption = page.getByRole("region", { name: "What the DJ is doing" });
    await expect(caption).toBeVisible({ timeout: 15_000 });
    await caption.getByRole("button", { name: "Open the inspector" }).click();
    await expect(panel).toBeVisible();
    await page.keyboard.press("i");
    await expect(panel).toBeHidden();

    // From the set log, once a transition has played: the sheet closes, the inspector opens.
    await page.getByRole("button", { name: "Skip", exact: true }).click();
    await page.goto(engine.console("#/log"));
    const sheet = page.getByRole("dialog", { name: "Set log" });
    const row = sheet.getByRole("button", { name: /→/ }).first();
    await expect(row).toBeVisible({ timeout: 60_000 });
    await row.click();
    await sheet.getByRole("button", { name: "Open in the inspector" }).click();
    await expect(sheet).toBeHidden();
    await expect(panel).toBeVisible();
    await expect(
      panel.getByRole("region", { name: "What was expected, and what happened" }),
    ).toBeVisible({
      timeout: 15_000,
    });
    await page.screenshot({ path: join(SHOTS, "inspector-live-played-1440x900.png") });
  } finally {
    await engine.stop();
  }
});

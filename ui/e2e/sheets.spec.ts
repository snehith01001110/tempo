// Library, Set log and Health as sheets over the show (SH-08), end to end: frozen frames of
// each sheet over a held show at three sizes (no text over text, none out of the window); then
// on the live console served by `dj serve --mock`: the library flow (L opens it over the show,
// the show keeps drawing, a song asked for next, Escape closes it), the log flow (a skip, a
// rating, the transition in the set log in words), Health, and the accessibility check on each.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const SIZES = [
  { width: 1280, height: 720 },
  { width: 1440, height: 900 },
  { width: 1728, height: 1117 },
] as const;
const SHEETS = [
  { kind: "library", name: "Library" },
  { kind: "log", name: "Set log" },
  { kind: "health", name: "Health" },
] as const;

async function violations(page: Page) {
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  return result.violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`,
  );
}

const framesDrawn = (page: Page) => page.evaluate(() => window.__djShow?.frames ?? 0);

test("frozen frames of each sheet over the show: no text overlaps at three sizes", async ({
  browser,
}) => {
  test.setTimeout(240_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8001, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const ctx = await browser.newContext({ viewport: size, colorScheme: "dark" });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => errors.push(e.message));
      for (const s of SHEETS) {
        await page.goto("about:blank");
        await page.goto(`${engine.url}/?story=blend&at=60&hold=1&sheet=${s.kind}#/mock/show`);
        const sheet = page.getByRole("dialog", { name: s.name });
        await expect(sheet).toBeVisible({ timeout: 15_000 });
        if (s.kind === "library") await expect(sheet.getByText("4 playable tracks")).toBeVisible();
        if (s.kind === "log")
          await expect(sheet.getByText(/rated (good|bad)/).first()).toBeVisible();
        if (s.kind === "health")
          await expect(sheet.getByText("Budgets as they stand")).toBeVisible();
        await page.waitForTimeout(400);
        const name = `sheet-${s.kind}-${size.width}x${size.height}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = faults(await textBoxes(page, true), size.width, size.height);
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "sheets-overlap.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("the library and the set log over the live show; Health; accessibility", async ({ page }) => {
  test.setTimeout(180_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ ...workspace(), port: 8002, ui: DIST });
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect(page.getByRole("button", { name: "Skip" })).toBeVisible();

    // The library: L opens it over the show, which keeps drawing behind it.
    await page.keyboard.press("l");
    const lib = page.getByRole("dialog", { name: "Library" });
    await expect(lib).toBeVisible();
    await expect(lib.getByText("4 playable tracks")).toBeVisible();
    // At least 20 frames a second, averaged over 3 s: one slow second on a shared CI machine
    // (19 frames in 25b760f's run) is not the show stopping.
    const before = await framesDrawn(page);
    await page.waitForTimeout(3000);
    expect(await framesDrawn(page)).toBeGreaterThan(before + 60);
    await expect(lib.getByRole("listitem").first()).toContainText(
      /any technique|no beat-matching|crossfade only/,
    );
    await page.screenshot({ path: join(SHOTS, "sheet-library-live-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    // RL-04: keys as names and Open Key codes by default; the setting changes every row; the
    // sellable build offers no number-and-letter codes.
    const keys = lib.getByRole("combobox", { name: "Show keys as" });
    await expect(keys).toHaveValue("names_and_open_key");
    await expect(keys.locator("option")).toHaveCount(3);
    await expect(lib.getByText(/^[A-G][#b]?m? · \d{1,2}[md]$/).first()).toBeVisible();
    await keys.selectOption("open_key");
    await expect(lib.getByText(/^\d{1,2}[md]$/).first()).toBeVisible();
    await expect(lib.getByText(/^[A-G][#b]?m? · \d{1,2}[md]$/)).toHaveCount(0);
    await keys.selectOption("names_and_open_key");
    await lib.getByRole("button", { name: "Play hiphop_85 next" }).click();
    await expect(
      page.getByRole("log", { name: "Notifications" }).getByText("Play next", { exact: true }),
    ).toBeVisible();
    // Open a song: its facts, its stems.
    await lib.getByRole("button", { name: "hiphop_85", exact: true }).click();
    await expect(lib.getByRole("region", { name: "Song: hiphop_85" })).toContainText(
      "not separated",
    );
    await page.keyboard.press("Escape");
    await expect(lib).toBeHidden();
    await expect(page.getByRole("button", { name: "Skip" })).toBeVisible();

    // The log flow: skip, sooner, rate the transition, find it in the set log in words.
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    const rate = page.getByRole("region", { name: "Rate the transition" });
    await expect(rate).toBeVisible({ timeout: 60_000 });
    // Collapsed by default: open it first.
    await rate.getByRole("button", { name: /^Rate/, expanded: false }).click();
    await rate.getByRole("button", { name: /Good/ }).click();
    await expect(rate.getByRole("status")).toHaveText(/Saved/);
    await page.getByRole("link", { name: "Set log" }).click();
    const log = page.getByRole("dialog", { name: "Set log" });
    await expect(log).toBeVisible();
    const row = log.getByRole("button", { name: /→/ }).first();
    await expect(row).toContainText("rated good", { timeout: 15_000 });
    await row.click();
    await expect(log.getByText(/^predicted$/)).toBeVisible();
    await page.screenshot({ path: join(SHOTS, "sheet-log-live-1440x900.png") });
    expect(await violations(page)).toEqual([]);

    // Health, from the dot.
    await page.getByRole("link", { name: /^Engine health/ }).click();
    const health = page.getByRole("dialog", { name: "Health" });
    await expect(health.getByText("Budgets as they stand")).toBeVisible();
    await expect(health.getByRole("row", { name: /^Render block, worst/ })).toBeVisible();
    await page.waitForTimeout(1500);
    await expect(health.getByRole("row", { name: /^Show, draw time p95/ })).toContainText(/\d ms/);
    await page.screenshot({ path: join(SHOTS, "sheet-health-live-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    await health.getByRole("button", { name: /^Close/ }).click();
    await expect(health).toBeHidden();
  } finally {
    await engine.stop();
  }
  expect(errors).toEqual([]);
});

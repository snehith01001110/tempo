// The console's Now screen at the owner's request (ADR 0031, owner requests): the larger title,
// the Up next card, the planner's choice revealed in it, and the mix panel while a transition
// plays. Frozen frames from the kit's `#/mock/show?hud=1&console=1` at three sizes, looked at
// and checked for text over text and text out of the window; then live
// against `dj serve --mock`: the card with the controls at rest, the mix panel after a skip,
// and the accessibility check.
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

type Book = { frames: { name: string; at: number }[]; mix: { name: string; at: number }[] };

async function open(page: Page, url: string, query: string) {
  await page.goto("about:blank");
  await page.goto(`${url}/${query}#/mock/show`);
  await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, { timeout: 15_000 });
  await page.waitForTimeout(250);
}

test("frozen frames of the Now screen: the card, the choice revealed, the mix; no overlaps", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8011, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const ctx = await browser.newContext({ viewport: size, colorScheme: "dark" });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => errors.push(e.message));
      await open(page, engine.url, "?at=1&hold=1");
      const book = await page.evaluate(
        () => (window as unknown as { __djLookbook: Book }).__djLookbook,
      );
      const at = (name: string) =>
        [...book.frames, ...book.mix].find((f) => f.name === name)?.at ?? 0;
      const before = at("before-gate") - 30;
      const frames = [
        { name: "now-upnext", q: `story=blend&at=${at("loud-hook")}&tags=1` },
        { name: "now-choice-rise", q: `story=blend&at=${before}&moments=1&since=${before - 1}` },
        { name: "now-choice-chose", q: `story=blend&at=${before}&moments=1&since=${before - 3}` },
        { name: "now-mix-coming", q: `story=blend&at=${at("before-gate") + 5}&moments=1` },
        { name: "now-mix-50", q: `story=blend&at=${at("blend-50")}&moments=1&tags=1` },
        { name: "now-mix-echo", q: `story=echo&at=${at("echo-75")}&moments=1` },
      ];
      const tag = `${size.width}x${size.height}`;
      for (const f of frames) {
        await open(page, engine.url, `?${f.q}&hold=1&hud=1&console=1`);
        await expect(page.getByRole("heading", { level: 3 })).toBeVisible();
        if (f.name === "now-upnext" || f.name.startsWith("now-choice"))
          await expect(page.getByRole("region", { name: "Up next" })).toBeVisible();
        if (f.name.startsWith("now-choice"))
          await expect(page.getByRole("region", { name: "Up next" })).toContainText(
            /Considered \d+ songs? · chose /,
          );
        if (f.name.startsWith("now-mix"))
          await expect(page.getByRole("region", { name: "The mix" })).toBeVisible();
        const name = `${f.name}-${tag}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = [...faults(await textBoxes(page), size.width, size.height)];
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "now-overlap.json"), `${JSON.stringify(report, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("live: the card while the controls rest, the mix panel through a skip; accessible", async ({
  page,
}) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ ...workspace(), port: 8012, ui: DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    const card = page.getByRole("region", { name: "Up next" });
    // The controls rest 3 s after the last input; then the card stands where the panel was.
    await page.mouse.move(700, 450);
    await expect(card).toHaveCount(0);
    await expect(card).toBeVisible({ timeout: 10_000 });
    await expect(card).toContainText(/Up next/);
    await page.screenshot({ path: join(SHOTS, "now-live-card-1440x900.png") });
    let result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
    expect(result.violations.map((v) => v.id)).toEqual([]);
    // A skip brings the transition within seconds: the mix panel shows it with now moving.
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    const mix = page.getByRole("region", { name: "The mix" });
    await expect(mix).toBeVisible({ timeout: 60_000 });
    await expect(mix).toContainText(/→/);
    await page.waitForTimeout(3500);
    await page.screenshot({ path: join(SHOTS, "now-live-mix-1440x900.png") });
    result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
    expect(result.violations.map((v) => v.id)).toEqual([]);
  } finally {
    await engine.stop();
  }
});

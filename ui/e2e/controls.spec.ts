// The controls over the show (SH-06, `docs/m10/4-show.md` section 2.5), end to end against
// `dj serve --mock`: Skip, Take a shortlisted song, Not this one, a rating; every control
// reached by the keyboard alone with a visible focus; the accessibility check with the
// controls shown and with them faded.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens", "show");
const OUT = join(import.meta.dirname, "..", "test-results");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

async function violations(page: Page) {
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  return result.violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`,
  );
}

/** Milliseconds from a press to the words that answer it (the toast's title). */
async function answered(page: Page, press: () => Promise<void>, title: string) {
  const log = page.getByRole("log", { name: "Notifications" });
  const before = await log.getByText(title, { exact: true }).count();
  const t0 = Date.now();
  await press();
  await expect(log.getByText(title, { exact: true })).toHaveCount(before + 1, {
    timeout: 10_000,
  });
  return Date.now() - t0;
}

test("Skip, take a shortlisted song, not this one, rate the transition", async ({ page }) => {
  test.setTimeout(180_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ ...workspace(), port: 7993, ui: DIST });
  const ms: Record<string, number> = {};
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    const next = page.getByRole("region", { name: "Next" });
    const take = next.getByRole("button", { name: /^Take / }).first();
    await expect(take).toBeVisible({ timeout: 30_000 });
    await page.screenshot({ path: join(SHOTS, "controls-shown-1440x900.png") });

    ms.take = await answered(page, () => take.click(), "Take");
    const steer = page.getByRole("group", { name: "Steer" });
    ms.veto = await answered(
      page,
      () => steer.getByRole("button", { name: /Not this one/ }).click(),
      "Not this one",
    );
    ms.skip = await answered(
      page,
      () => page.getByRole("button", { name: "Skip" }).click(),
      "Skip",
    );
    await page.getByRole("button", { name: "Skip" }).click();

    const rate = page.getByRole("region", { name: "Rate the transition" });
    await expect(rate).toBeVisible({ timeout: 60_000 });
    // Collapsed by default (the owner's request): a slim handle, no thumbs until it opens.
    const handle = rate.getByRole("button", { name: /^Rate/, expanded: false });
    await expect(handle).toBeVisible();
    await expect(rate.getByRole("button", { name: /Good/ })).toHaveCount(0);
    await page.screenshot({ path: join(SHOTS, "rate-collapsed-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    await handle.click();
    await expect(rate.getByRole("button", { name: /Hide/, expanded: true })).toBeVisible();
    await page.screenshot({ path: join(SHOTS, "rate-open-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    await rate.getByRole("button", { name: /Good/ }).click();
    await expect(rate.getByRole("status")).toHaveText(/Saved/);
    await page.screenshot({ path: join(SHOTS, "controls-rated-1440x900.png") });
    // Rated: the card goes within the acknowledgement and does not come back.
    await expect(rate).toHaveCount(0, { timeout: 3_000 });
    await page.waitForTimeout(1_500);
    await expect(rate).toHaveCount(0);
    await page.screenshot({ path: join(SHOTS, "rate-gone-1440x900.png") });
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "controls-answer-ms.json"), `${JSON.stringify(ms)}\n`);
});

test("every control by keyboard alone, with a visible focus; the controls fade and come back", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const engine = await startEngine({ ...workspace(), port: 7994, ui: DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect(
      page
        .getByRole("region", { name: "Next" })
        .getByRole("button", { name: /^Take / })
        .first(),
    ).toBeVisible({ timeout: 30_000 });
    // Tab through the page from the top: every control gets the focus, each with an outline.
    const reached: { name: string; outline: string }[] = [];
    for (let k = 0; k < 60; k++) {
      await page.keyboard.press("Tab");
      const f = await page.evaluate(() => {
        const el = document.activeElement as HTMLElement | null;
        if (!el || el === document.body) return null;
        const cs = getComputedStyle(el);
        return {
          name: (
            el.getAttribute("aria-label") ??
            (el as HTMLInputElement).labels?.[0]?.textContent ??
            el.textContent ??
            ""
          )
            .trim()
            .slice(0, 40),
          outline: `${cs.outlineStyle} ${cs.outlineWidth}`,
        };
      });
      if (!f) continue;
      if (reached.some((r) => r.name === f.name) && f.name === reached[0]?.name) break;
      reached.push(f);
    }
    const names = reached.map((r) => r.name);
    for (const want of [
      /^Library/,
      /^Set log/,
      /^Engine health/,
      /^Open display/,
      /^Fullscreen/,
      /^Stop/,
      /^Keys/,
      /^Take /,
      /^Search the library/,
      /^Style/,
      /^Not this one/,
      /^Technique/,
      /^Skip/,
    ])
      expect(
        names.some((n) => want.test(n)),
        `${want} in ${names.join(" | ")}`,
      ).toBe(true);
    for (const r of reached) expect(r.outline, r.name).not.toMatch(/^none/);
    writeFileSync(join(OUT, "controls-tab-order.json"), `${JSON.stringify(reached, null, 2)}\n`);

    // Shown: no violations. Then nothing is touched and nothing has the focus for 3 s: they
    // fade, and still no violations.
    await page.mouse.move(700, 400);
    expect(await violations(page)).toEqual([]);
    await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await expect(page.locator("[data-controls]")).toHaveAttribute("data-controls", "hidden", {
      timeout: 6000,
    });
    await page.screenshot({ path: join(SHOTS, "controls-faded-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    // A key brings them back.
    await page.keyboard.press("Shift");
    await expect(page.locator("[data-controls]")).toHaveAttribute("data-controls", "shown");
  } finally {
    await engine.stop();
  }
});

test("the style slider (TX-10, SH-10): shows the set's style, sets a new one, the status follows", async ({
  page,
}) => {
  test.setTimeout(120_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ ...workspace(), port: 7995, ui: DIST });
  const status = async () =>
    (
      await (
        await fetch(`${engine.url}/v1/status`, {
          headers: { Authorization: `Bearer ${engine.token}` },
        })
      ).json()
    ).style as number | null;
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    const slider = page.getByRole("slider", { name: "Style" });
    await expect(slider).toBeEnabled({ timeout: 30_000 });
    const box = page.locator("div", { has: slider }).last();
    expect(await status()).toBe(0.5);
    await expect(box).toContainText("0.50");
    await page.screenshot({ path: join(SHOTS, "style-0.50-1440x900.png") });
    // Four steps up by keys: one command once they settle, answered in words.
    const ms = await answered(
      page,
      async () => {
        await slider.focus();
        for (let k = 0; k < 4; k++) await page.keyboard.press("ArrowRight");
      },
      "Style",
    );
    await expect(box).toContainText("0.70");
    await expect.poll(status, { timeout: 10_000 }).toBe(0.7);
    await expect(slider).toHaveValue("0.7");
    await expect(page.getByRole("log", { name: "Notifications" })).toContainText(
      "style 0.70 from the next transition planned",
    );
    // The slider takes arrows only: S still skips while it has the focus.
    await answered(page, () => page.keyboard.press("s"), "Skip");
    await page.screenshot({ path: join(SHOTS, "style-0.70-1440x900.png") });
    expect(await violations(page)).toEqual([]);
    // The cluster beside the inspector in the smallest window: Skip, the style and the rest in
    // view, no text over text.
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.keyboard.press("i");
    await expect(page.getByRole("complementary")).toBeVisible();
    await page.mouse.move(400, 300);
    await page.waitForTimeout(500);
    for (const control of [
      page.getByRole("slider", { name: "Style" }),
      page.getByRole("button", { name: /Not this one/ }),
      page.getByRole("button", { name: "Skip" }),
    ]) {
      const box = await control.boundingBox();
      expect(box?.x ?? -1).toBeGreaterThanOrEqual(0);
    }
    await page.screenshot({ path: join(SHOTS, "style-inspector-1280x720.png") });
    const overlaps = faults(await textBoxes(page, true), 1280, 720).filter(
      (f) =>
        f.includes("Style") || f.includes("regular") || f.includes("funky") || f.includes("0.70"),
    );
    expect(overlaps).toEqual([]);
    writeFileSync(join(OUT, "style-answer-ms.json"), `${JSON.stringify({ style: ms })}\n`);
  } finally {
    await engine.stop();
  }
});

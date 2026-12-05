// The room display (HU-09, HU-12), end to end: opened from the control screen as its own
// window, it connects, goes through the scenes of a transition, can be identified, and keeps
// running when the control window closes. Screenshots of each scene for review.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { scenesSeen, watchScenes } from "./scenes.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens", "display");

/** A screenshot named by its step and the scene actually showing. */
async function shot(page: Page, name: string) {
  mkdirSync(SHOTS, { recursive: true });
  const scene = await page.locator("[data-scene]").getAttribute("data-scene");
  const step = await page.locator("[data-scene]").getAttribute("data-step");
  await page.screenshot({ path: join(SHOTS, `${name}-${scene}${step ? `-${step}` : ""}.png`) });
}

test("the display opens from the control screen and follows the set", async ({ page, context }) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ ...workspace(), port: 7986, ui: DIST });
  try {
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    const [display] = await Promise.all([
      context.waitForEvent("page"),
      page.getByRole("button", { name: "Open display" }).click(),
    ]);
    await display.setViewportSize({ width: 1920, height: 1080 });
    const scene = display.locator("[data-scene]");
    await expect(scene).toHaveAttribute("data-scene", "solo", { timeout: 30_000 });
    await display.waitForTimeout(1500);
    await shot(display, "1-solo");
    // The control screen learns the display is there.
    await expect(page.getByRole("button", { name: "Identify" })).toBeVisible();
    await page.getByRole("button", { name: "Identify" }).click();
    await expect(display.getByText("DISPLAY", { exact: true })).toBeVisible();
    // Skip, then sooner: a short reveal, then the mix. Each can last about two seconds (a
    // one-bar echo-out), so the page records every scene it shows (scenes.ts).
    await watchScenes(display);
    await page.getByRole("button", { name: "Skip" }).click();
    await page.getByRole("button", { name: "Skip" }).click();
    const seen = (re: RegExp) => async () => (await scenesSeen(display)).some((s) => re.test(s));
    await expect.poll(seen(/^(reveal|mix)$/), { timeout: 30_000 }).toBe(true);
    await shot(display, "2-reveal-or-mix");
    await expect.poll(seen(/^mix$/), { timeout: 30_000 }).toBe(true);
    await shot(display, "3-mix");
    await expect(scene).toHaveAttribute("data-scene", /settle|solo/, { timeout: 60_000 });
    await shot(display, "4-after");
    // The display keeps its own connection when the control window closes.
    await page.close();
    const before = await display.locator("[data-scene]").getAttribute("data-scene");
    await display.waitForTimeout(2000);
    await expect(display.getByRole("alert")).toHaveCount(0);
    // No control on the clean route: not even the style slider (SH-10).
    await expect(display.getByRole("slider")).toHaveCount(0);
    await expect(display.getByRole("button")).toHaveCount(0);
    expect(before).toBeTruthy();
  } finally {
    await engine.stop();
  }
});

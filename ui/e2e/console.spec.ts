// The operator console served by `dj serve --ui`, end to end: load, skip, crash and resume.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens");
const PORT = 7979;

/** A screenshot for reviewers (an agent cannot see the UI), attached to the report too. */
async function shot(page: Page, name: string) {
  mkdirSync(SHOTS, { recursive: true });
  const path = join(SHOTS, `${name}.png`);
  await page.screenshot({ path, fullPage: true });
  await test.info().attach(name, { path, contentType: "image/png" });
}

const heading = (page: Page) =>
  page.getByRole("region", { name: "Now playing" }).getByRole("heading", { level: 3 });

test("loads from dj serve, skips, survives a crash and resumes", async ({ page }) => {
  const ws = workspace();
  let engine = await startEngine({ ...ws, port: PORT, ui: DIST });
  try {
    // 1. The page comes from dj serve itself and shows the --first track.
    await page.goto(`${engine.url}/`);
    await expect(heading(page)).toHaveText("house_124_am");
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect(page.getByRole("progressbar", { name: "Position in the track" })).toBeVisible();
    const session = await page.locator("[data-session]").getAttribute("data-session");
    expect(session).toBeTruthy();
    await page.waitForTimeout(1500);
    await shot(page, "1-playing");

    // 2. Skip asks the DJ to leave the song at a good moment (within a minute); asked again,
    // sooner (within two bars). A toast each time, a transition, then the next track.
    await page.getByRole("button", { name: "Skip" }).click();
    const log = page.getByRole("log", { name: "Notifications" });
    await expect(log.getByText(/skipping/)).toBeVisible();
    await page.getByRole("button", { name: "Skip" }).click();
    await expect(log.getByText(/sooner/)).toBeVisible();
    await shot(page, "2-skip-acknowledged");
    await expect(
      page.getByRole("region", { name: "Transition" }).getByText(/ is out /),
    ).toBeVisible({ timeout: 30_000 });
    await shot(page, "3-transition");
    await expect(heading(page)).not.toHaveText("house_124_am", { timeout: 60_000 });
    const playing = (await heading(page).textContent()) ?? "";
    // Let the session snapshot (written every second) catch up with the new track.
    await page.waitForTimeout(3000);
    await shot(page, "4-next-track");

    // 3. A crash: the page says so and keeps the last state, dimmed.
    await engine.stop("SIGKILL");
    // Other alerts may be showing (tracks analysed without the beat model, in CI).
    const lost = page.getByRole("alert").filter({ hasText: "Connection to the engine lost" });
    await expect(lost).toBeVisible();
    await expect(page.getByRole("main")).toHaveAttribute("data-dimmed", "true");
    await expect(heading(page)).toHaveText(playing);
    await shot(page, "5-engine-down");

    // A restart with --resume on the same port: the page reconnects by itself, sees a new
    // session, and shows the resumed track.
    engine = await startEngine({ ...ws, port: PORT, ui: DIST, resume: true });
    await expect(page.getByText("Engine connection: live")).toBeVisible({ timeout: 30_000 });
    await expect(lost).toHaveCount(0);
    const resumed = await page.locator("[data-session]").getAttribute("data-session");
    expect(resumed).toBeTruthy();
    expect(resumed).not.toBe(session);
    await expect(heading(page)).toHaveText(playing);
    await page.waitForTimeout(1500);
    await shot(page, "6-resumed");
  } finally {
    await engine.stop();
  }
});

test("the library view lists the tracks", async ({ page }) => {
  const ws = workspace();
  const engine = await startEngine({ ...ws, port: PORT + 1, ui: DIST });
  try {
    await page.goto(`${engine.url}/#/library`);
    await expect(page.getByText("4 playable tracks")).toBeVisible();
    await shot(page, "7-library");
  } finally {
    await engine.stop();
  }
});

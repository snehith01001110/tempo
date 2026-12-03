// The operator console served by `dj serve --ui`, end to end: load, skip, rate, crash and
// resume.
import { mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens");
const PORT = 7979;

/** A screenshot for reviewers (an agent cannot see the UI), attached to the report too. */
async function shot(page: Page, name: string) {
  // WebKit's run (RL-06) writes its screenshots in a folder of its own.
  const project = test.info().project.name;
  const dir = project === "chromium" ? SHOTS : join(SHOTS, project);
  mkdirSync(dir, { recursive: true });
  const path = join(dir, `${name}.png`);
  await page.screenshot({ path, fullPage: true });
  await test.info().attach(name, { path, contentType: "image/png" });
}

const heading = (page: Page) =>
  page.getByRole("region", { name: "Now playing" }).getByRole("heading", { level: 3 });

test("loads from dj serve, skips, rates, survives a crash and resumes", async ({ page }) => {
  const ws = workspace();
  let engine = await startEngine({ ...ws, port: PORT, ui: DIST });
  try {
    // 1. The page comes from dj serve itself and shows the --first track.
    await page.goto(engine.console());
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

    // Rating it: one tap for the verdict, then a reason; both reach feedback.jsonl.
    const rate = page.getByRole("region", { name: "Rate the transition" });
    await expect(rate).toBeVisible();
    // Collapsed by default: open it first.
    await rate.getByRole("button", { name: /^Rate/, expanded: false }).click();
    await rate.getByRole("button", { name: /Bad/ }).click();
    await expect(rate.getByRole("status")).toHaveText(/Saved/);
    // Key 1 toggles the first reason the card offers for this technique.
    const first = rate.getByRole("group").getByRole("button").first();
    await page.keyboard.press("1");
    await expect(first).toHaveAttribute("aria-pressed", "true");
    await expect(rate.getByRole("status")).toHaveText(/Saved/);
    await shot(page, "3b-rated");
    const ratings = readFileSync(join(ws.home, "feedback.jsonl"), "utf8")
      .trim()
      .split("\n")
      .map((l) => JSON.parse(l));
    expect(ratings.at(-1)).toMatchObject({ verdict: "down" });
    expect(ratings.at(-1).reasons).toHaveLength(1);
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

    // A restart with a new token (RL-05): the page cannot reconnect, and says why.
    const token = engine.token;
    engine = await startEngine({ ...ws, port: PORT, ui: DIST, resume: true });
    await expect(page.getByText(/did not accept this page's key/)).toBeVisible({
      timeout: 30_000,
    });
    await shot(page, "5b-key-refused");
    await engine.stop();

    // A restart with --resume on the same port and the same token (as whoever starts the
    // engine can do): the page reconnects by itself, sees a new session, and shows the
    // resumed track.
    engine = await startEngine({ ...ws, port: PORT, ui: DIST, resume: true, token });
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
    await page.goto(engine.console("#/library"));
    await expect(page.getByText("4 playable tracks")).toBeVisible();
    await shot(page, "7-library");
    // Open a song: its shape, facts and why it is limited, if it is.
    await page.getByRole("button", { name: "hiphop_85", exact: true }).click();
    await expect(page.getByRole("region", { name: /Song: hiphop_85/ })).toBeVisible();
    await page.waitForTimeout(500);
    await shot(page, "8-library-song");
  } finally {
    await engine.stop();
  }
});

// Choosing music from the console: start with none, choose a folder, stop, resume (ADR 0021).
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens");

async function shot(page: Page, name: string) {
  mkdirSync(SHOTS, { recursive: true });
  const path = join(SHOTS, `${name}.png`);
  await page.screenshot({ path, fullPage: true });
  await test.info().attach(name, { path, contentType: "image/png" });
}

const now = (page: Page) => page.getByRole("region", { name: "Now playing" });

test("starts with no music, plays the folder chosen, stops and resumes", async ({ page }) => {
  const ws = workspace();
  // A stand-in for the macOS folder picker: it "chooses" the test music.
  const engine = await startEngine({
    home: ws.home,
    port: 7985,
    ui: DIST,
    env: { DJ_FOLDER_PICKER: `printf '%s' '${ws.music}'` },
  });
  try {
    await page.goto(`${engine.url}/`);
    await expect(now(page).getByRole("heading", { level: 3 })).toHaveText("No music yet");
    await shot(page, "m1-no-music");

    await now(page).getByRole("button", { name: "Choose a music folder" }).click();
    await expect(page.getByRole("status")).toContainText("Analysing music");
    await shot(page, "m2-analysing");
    await expect(now(page).getByRole("progressbar")).toBeVisible({ timeout: 120_000 });
    const track = (await now(page).getByRole("heading", { level: 3 }).textContent()) ?? "";
    expect(track).not.toBe("");
    await expect(page.getByText("music", { exact: true })).toBeVisible();
    await page.waitForTimeout(2500);
    await shot(page, "m3-playing");

    await page.getByRole("button", { name: "Stop" }).click();
    await expect(now(page).getByRole("heading", { level: 3 })).toHaveText("Stopped");
    await shot(page, "m4-stopped");

    await now(page).getByRole("button", { name: "Resume" }).click();
    await expect(now(page).getByRole("heading", { level: 3 })).toHaveText(track, {
      timeout: 60_000,
    });
    await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();
  } finally {
    await engine.stop();
  }
});

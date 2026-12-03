// The Licences sheet (RL-03): the third-party notices the engine was built with, opened from
// Health, with no WCAG A or AA violations. No music is needed.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SHOTS = join(import.meta.dirname, "..", "test-results", "screens");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

test("Health shows the third-party notices on demand", async ({ page }) => {
  const { home } = workspace();
  const engine = await startEngine({ home, port: 7991, ui: DIST });
  try {
    await page.goto(engine.console("#/health"));
    await page.getByRole("button", { name: "Show licences" }).click();
    const notices = page.getByRole("region", { name: "Third-party notices" });
    await expect(notices).toContainText("THIRD-PARTY NOTICES");
    await expect(notices).toContainText("symphonia-core 0.6.1");
    await expect(notices).toContainText("react 19.3.1");
    mkdirSync(SHOTS, { recursive: true });
    const path = join(SHOTS, "licences.png");
    await page.screenshot({ path });
    await test.info().attach("licences", { path, contentType: "image/png" });
    const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
    expect(result.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
  } finally {
    await engine.stop();
  }
});

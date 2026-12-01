// Automated accessibility checks in a real browser (contrast needs computed styles), on the
// live console and on the component kit in both themes.
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
// A build made with VITE_KIT=1, which includes #/kit.
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

async function violations(page: Page) {
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  return result.violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`,
  );
}

test("the console has no WCAG A or AA violations", async ({ page }) => {
  const engine = await startEngine({ ...workspace(), port: 7981, ui: DIST });
  try {
    await page.goto(`${engine.url}/`);
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await page.waitForTimeout(1000);
    expect(await violations(page)).toEqual([]);
  } finally {
    await engine.stop();
  }
});

for (const theme of ["dark", "light"] as const) {
  test(`the component kit has no WCAG A or AA violations (${theme})`, async ({ page }) => {
    const engine = await startEngine({ ...workspace(), port: 7982, ui: KIT_DIST });
    try {
      await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
      await page.goto(`${engine.url}/#/kit`);
      await expect(page.getByRole("heading", { name: "Component kit" })).toBeVisible();
      if (theme === "light") await page.getByRole("button", { name: "Theme: dark" }).click();
      await expect(page.getByRole("button", { name: `Theme: ${theme}` })).toBeVisible();
      const path = join(import.meta.dirname, "..", "test-results", "screens", `kit-${theme}.png`);
      await page.screenshot({ path, fullPage: true });
      await test.info().attach(`kit-${theme}`, { path, contentType: "image/png" });
      expect(await violations(page)).toEqual([]);
    } finally {
      await engine.stop();
    }
  });
}

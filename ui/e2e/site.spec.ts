// The starter website in `site/` (RL-10): no WCAG A or AA violations in either colour scheme,
// and nothing loaded from anywhere but its own folder. No engine is needed.
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

const SITE = join(import.meta.dirname, "..", "..", "site");
const INDEX = pathToFileURL(join(SITE, "index.html")).href;
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

for (const scheme of ["dark", "light"] as const) {
  test(`the starter site is accessible and self-contained (${scheme})`, async ({ page }) => {
    const requests: string[] = [];
    page.on("request", (r) => requests.push(r.url()));
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(INDEX);
    await expect(
      page.getByRole("heading", { level: 1, name: "An automatic DJ for your Mac" }),
    ).toBeVisible();

    const path = join(import.meta.dirname, "..", "test-results", "screens", `site-${scheme}.png`);
    await page.screenshot({ path, fullPage: true });
    await test.info().attach(`site-${scheme}`, { path, contentType: "image/png" });

    const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
    const violations = result.violations.map(
      (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`,
    );
    expect(violations).toEqual([]);

    const siteRoot = pathToFileURL(SITE).href;
    const foreign = requests.filter((u) => !u.startsWith(`${siteRoot}/`));
    expect(foreign).toEqual([]);
    expect(requests.length).toBeGreaterThanOrEqual(2); // the page and its stylesheet
  });
}

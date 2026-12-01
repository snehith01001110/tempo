// WCAG contrast of the colour tokens, computed from tokens.css itself. A cheap guard; the
// rendered pages are also checked in a real browser (UI-18).
import { readFileSync } from "node:fs";
import { join } from "node:path";

const css = readFileSync(join(__dirname, "tokens.css"), "utf8");

/** The colour tokens of the block whose selector starts with `selector`. */
function theme(selector: string): Record<string, string> {
  const start = css.indexOf(selector);
  const block = css.slice(css.indexOf("{", start) + 1, css.indexOf("}", start));
  return Object.fromEntries(
    [...block.matchAll(/--color-([\w-]+):\s*(#[0-9a-f]{6})/g)].map((m) => [m[1], m[2]]),
  );
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

const themes = {
  dark: theme(':root[data-theme="dark"]'),
  light: theme(':root[data-theme="light"]'),
};

test.each(Object.entries(themes))("%s theme text meets WCAG AA on every surface", (_, t) => {
  for (const surface of ["bg", "surface", "surface-raised"]) {
    for (const text of ["text", "text-muted", "accent", "ok", "warn", "danger"]) {
      const ratio = contrast(t[text] ?? "", t[surface] ?? "");
      expect(ratio, `${text} on ${surface}: ${ratio.toFixed(2)}`).toBeGreaterThanOrEqual(4.5);
    }
  }
  expect(contrast(t["on-accent"] ?? "", t.accent ?? "")).toBeGreaterThanOrEqual(4.5);
  expect(contrast(t["on-danger"] ?? "", t.danger ?? "")).toBeGreaterThanOrEqual(4.5);
  // Focus rings and meter fills are non-text: 3:1.
  for (const ui of ["focus", "accent", "ok", "warn", "danger"]) {
    expect(contrast(t[ui] ?? "", t.track ?? ""), `${ui} on track`).toBeGreaterThanOrEqual(3);
  }
});

test("the system light theme repeats the explicit light theme", () => {
  const system = theme("@media (prefers-color-scheme: light)");
  expect(system).toEqual(themes.light);
});

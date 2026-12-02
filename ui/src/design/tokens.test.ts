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

/** A `--name: #hex` token from the first `:root` block that declares it. */
function token(name: string): string {
  const m = css.match(new RegExp(`--${name}:\\s*(#[0-9a-f]{6})`));
  return m?.[1] ?? "";
}

const LANES = ["lane-bass", "lane-other", "lane-drums", "lane-vocals"];

test("lane colours stand out on every dark surface (3:1, non-text)", () => {
  for (const lane of LANES) {
    for (const surface of ["bg", "surface", "surface-raised"]) {
      const ratio = contrast(token(lane), themes.dark[surface] ?? "");
      expect(ratio, `${lane} on ${surface}`).toBeGreaterThanOrEqual(3);
    }
  }
});

/** Linear RGB of a hex colour. */
function linear(hex: string): [number, number, number] {
  return [1, 3, 5].map((i) => {
    const c = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
}

/** CIE L*a*b* of linear RGB (D65). */
function lab([r, g, b]: [number, number, number]): [number, number, number] {
  const x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
  const y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  const z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
  const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
  return [116 * f(y) - 16, 500 * (f(x) - f(y)), 200 * (f(y) - f(z))];
}

// Machado, Oliveira & Fernandes (2009), severity 1, on linear RGB.
const SIMULATIONS: Record<string, number[][]> = {
  none: [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  protanopia: [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  deuteranopia: [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
};

/** Smallest colour difference (CIE76 ΔE) any two lanes may have under each simulation. */
const MIN_DELTA_E = 20;

test.each(Object.entries(SIMULATIONS))("every pair of lane colours stays apart (%s)", (_, m) => {
  const seen = LANES.map((l) => {
    const c = linear(token(l));
    return lab(
      m.map((row) =>
        Math.min(
          1,
          Math.max(0, (row[0] ?? 0) * c[0] + (row[1] ?? 0) * c[1] + (row[2] ?? 0) * c[2]),
        ),
      ) as [number, number, number],
    );
  });
  for (let i = 0; i < seen.length; i++) {
    for (let j = i + 1; j < seen.length; j++) {
      const a: [number, number, number] = seen[i] ?? [0, 0, 0];
      const b: [number, number, number] = seen[j] ?? [0, 0, 0];
      const d = Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
      expect(d, `${LANES[i]} vs ${LANES[j]}`).toBeGreaterThanOrEqual(MIN_DELTA_E);
    }
  }
});

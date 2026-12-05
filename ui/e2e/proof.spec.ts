// The show's proof (SH-11): the look book again on the finished show, with the console's words
// over it, at the three sizes (1280 × 720, 1440 × 900, 1728 × 1117 at pixel ratio 2), with a
// mashup, a tease, the recorded roll into a drop and the inspector open; no text over text or
// out of the window. Frames go to `test-results/screens/show/sh11-*.png` to be looked at. Then
// accessibility: the scene's names, the countdown spoken at 30 s and 10 s only, axe on frozen
// frames with the inspector open; on the live console axe on the show, each sheet and the
// inspector, reached by keyboard alone; Reduce Motion (no pulse, no slide); and beside the
// inspector in a 1280 px window, a toast never lies over the controls. SH-10's link caption: a
// link of each kind, made by hand, over the blend at the three sizes (`sh10-link-*.png`).
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { faults, textBoxes } from "./text.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const SIZES = [
  { width: 1280, height: 720, ratio: 1 },
  { width: 1440, height: 900, ratio: 1 },
  { width: 1728, height: 1117, ratio: 2 },
] as const;

type Frame = { name: string; story: string; at: number; link?: string; caption?: string };
type Book = { frames: Frame[]; proof: Frame[]; links: Frame[] };

async function violations(page: Page) {
  const result = await new AxeBuilder({ page }).withTags(TAGS).analyze();
  return result.violations.map(
    (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(" ")).join(", ")})`,
  );
}

async function open(page: Page, url: string, query: string) {
  await page.goto("about:blank");
  await page.goto(`${url}/${query}#/mock/show`);
  await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, { timeout: 15_000 });
  await page.waitForTimeout(250);
}

test("SH-11 frames: the look book with the console's words at three sizes; a mashup, a tease, a roll into a drop, the inspector, the link caption; no overlaps", async ({
  browser,
}) => {
  test.setTimeout(400_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8361, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  const axe: Record<string, string[]> = {};
  try {
    for (const size of SIZES) {
      const ctx = await browser.newContext({
        viewport: { width: size.width, height: size.height },
        deviceScaleFactor: size.ratio,
        colorScheme: "dark",
      });
      const page = await ctx.newPage();
      page.on("pageerror", (e) => errors.push(e.message));
      await open(page, engine.url, "?at=1&hold=1");
      const book = await page.evaluate(
        () => (window as unknown as { __djLookbook: Book }).__djLookbook,
      );
      const tag = `${size.width}x${size.height}`;
      for (const f of [...book.frames, ...book.proof, ...book.links]) {
        const link = f.link ? `&link=${f.link}` : "";
        await open(
          page,
          engine.url,
          `?story=${f.story}&at=${f.at}&hold=1&hud=1&console=1&moments=1&renderer=webgl${link}`,
        );
        await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", "webgl");
        const name = `${f.link ? "sh10" : "sh11"}-${f.name}-${tag}`;
        // The link caption says the mock's words whole, on one line, inside the window.
        if (f.caption) {
          const caption = page.locator("[data-caption='link']");
          await expect(caption).toHaveText(f.caption);
          const whole = await caption.evaluate(
            (el) => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().height < 60,
          );
          expect(whole, `${name}: the link caption is cut or wraps`).toBe(true);
        }
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        if (f.name === "roll-ahead")
          await expect(page.getByRole("region", { name: "The mix" })).toContainText(
            "A rolls 2 beats down to half a beat ×4",
          );
        report[name] = [...faults(await textBoxes(page), size.width, size.height)];
      }
      // The inspector open over a roll (as played, measured by its audition), a mashup and a
      // tease (each as next).
      const at = (n: string) => book.proof.find((f) => f.name === n)?.at ?? 60;
      for (const [story, inspect, when] of [
        ["roll", "auditioned", at("roll-after")],
        ["mashup", "next", at("mashup-passage") - 10],
        ["tease", "next", at("tease-ahead")],
      ] as const) {
        await open(
          page,
          engine.url,
          `?story=${story}&at=${when}&hold=1&moments=1&inspect=${inspect}`,
        );
        const panel = page.getByRole("complementary", { name: /→/ });
        await expect(panel).toBeVisible();
        await panel.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
        const name = `sh11-inspect-${story}-${tag}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = [...faults(await textBoxes(page, true), size.width, size.height)];
        if (size.width === 1440) axe[name] = await violations(page);
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(
    join(OUT, "sh11-frames.json"),
    `${JSON.stringify({ overlaps: report, axe }, null, 2)}\n`,
  );
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  for (const [k, v] of Object.entries(axe)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

test("SH-11 names: Now playing, the progress bar, a silent timer; the countdown speaks at 30 s and 10 s only", async ({
  page,
}) => {
  test.setTimeout(90_000);
  const engine = await startEngine({ home: workspace().home, port: 8362, ui: KIT_DIST });
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    // The blend story, playing (not held) from 31.5 s before its start.
    await open(page, engine.url, "?at=1&hold=1");
    const start = await page.evaluate(() => {
      const f = (window as unknown as { __djLookbook: Book }).__djLookbook.frames;
      // "before-gate" is 10 s before the blend.
      return (f.find((x) => x.name === "before-gate")?.at ?? 0) + 10;
    });
    await open(page, engine.url, `?story=blend&at=${start - 31.5}&hud=1&console=1`);
    const now = page.getByRole("region", { name: "Now playing" });
    await expect(now.getByRole("heading", { level: 3 })).toHaveText("house_124_am");
    await expect(now.getByRole("progressbar", { name: "Position in the track" })).toHaveAttribute(
      "aria-valuetext",
      /of 2:51; the mix into /,
    );
    const timer = now.getByRole("timer", { name: "Next mix in" });
    await expect(timer).not.toHaveAttribute("aria-live");
    // Every change of the live region's words while the countdown runs from 0:31 to 0:08.
    await now.locator("[aria-live='polite']").evaluate((el) => {
      const w = window as unknown as { __said: string[] };
      w.__said = [];
      new MutationObserver(() => {
        const t = el.textContent ?? "";
        if (t && t !== w.__said[w.__said.length - 1]) w.__said.push(t);
      }).observe(el, { childList: true, characterData: true, subtree: true });
    });
    const seen = new Set<string>();
    const until = Date.now() + 24_000;
    while (Date.now() < until) {
      seen.add((await timer.textContent()) ?? "");
      await page.waitForTimeout(400);
    }
    // The timer counted every second it showed ...
    expect(seen.size).toBeGreaterThan(15);
    // ... and the region said two things.
    const said = await page.evaluate(() => (window as unknown as { __said: string[] }).__said);
    expect(said).toEqual([
      "Next mix in 30 seconds, into house_48k_124",
      "Next mix in 10 seconds, into house_48k_124",
    ]);
    writeFileSync(join(OUT, "sh11-spoken.json"), `${JSON.stringify({ said }, null, 2)}\n`);
  } finally {
    await engine.stop();
  }
});

/** The pulse's beat kick (its part above the steady glow of the level), every 50 ms for
 * `ms`: its largest. */
const pulseMax = (page: Page, ms: number) =>
  page.evaluate(async (ms) => {
    let most = 0;
    const end = performance.now() + ms;
    while (performance.now() < end) {
      const p = (window as unknown as { __djShow?: { scene: { pulse: { kick: number } } } })
        .__djShow?.scene?.pulse;
      most = Math.max(most, p?.kick ?? 0);
      await new Promise((r) => setTimeout(r, 50));
    }
    return most;
  }, ms);

test("SH-11 live: axe on the show, each sheet and the inspector, reached by keyboard alone; Reduce Motion", async ({
  page,
}) => {
  test.setTimeout(180_000);
  const engine = await startEngine({ ...workspace(), port: 8363, ui: DIST });
  const found: Record<string, string[]> = {};
  try {
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await expect.poll(() => page.evaluate(() => window.__djShow?.frames ?? 0)).toBeGreaterThan(10);
    // Motion as usual: the now line's pulse lights on the beats.
    const pulseOn = await pulseMax(page, 3000);
    expect(pulseOn).toBeGreaterThan(0);
    found.show = await violations(page);

    /** Tab until the focus is on `name`; then Enter. */
    const tabTo = async (name: RegExp) => {
      for (let i = 0; i < 60; i++) {
        await page.keyboard.press("Tab");
        const at = await page.evaluate(
          () =>
            document.activeElement?.getAttribute("aria-label") ??
            document.activeElement?.textContent ??
            "",
        );
        if (name.test(at.trim())) {
          await page.keyboard.press("Enter");
          return;
        }
      }
      throw new Error(`Tab never reached ${name}`);
    };
    // Each sheet by keyboard alone, closed with Escape.
    await page.keyboard.press("l");
    await expect(page.getByRole("dialog", { name: "Library" })).toBeVisible();
    found.library = await violations(page);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Library" })).toBeHidden();
    await tabTo(/^Set log/);
    await expect(page.getByRole("dialog", { name: "Set log" })).toBeVisible();
    found.log = await violations(page);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Set log" })).toBeHidden();
    await tabTo(/^Engine health/);
    await expect(page.getByRole("dialog", { name: "Health" })).toBeVisible();
    found.health = await violations(page);
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Health" })).toBeHidden();
    // The inspector: I opens it with the focus in it, Escape closes it.
    await page.keyboard.press("i");
    const panel = page.getByRole("complementary", { name: /→|Inspector/ });
    await expect(panel).toBeFocused();
    await expect(panel.getByRole("region", { name: "Why this song" })).toBeVisible({
      timeout: 15_000,
    });
    // Once it has slid in (mid-slide its buttons are partly transparent).
    await panel.evaluate((el) => Promise.all(el.getAnimations().map((a) => a.finished)));
    found.inspector = await violations(page);
    await page.keyboard.press("Escape");
    await expect(panel).toBeHidden();

    // Reduce Motion: no pulse, and the inspector does not slide in.
    await page.emulateMedia({ reducedMotion: "reduce" });
    await expect
      .poll(() => page.evaluate(() => matchMedia("(prefers-reduced-motion: reduce)").matches))
      .toBe(true);
    // The show takes it at its next render.
    await page.waitForTimeout(500);
    expect(await pulseMax(page, 3000)).toBe(0);
    await page.keyboard.press("i");
    await expect(panel).toBeVisible();
    expect(await panel.evaluate((el) => el.getAnimations().length)).toBe(0);
    found["inspector-reduced"] = await violations(page);
    await page.keyboard.press("Escape");
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "sh11-axe.json"), `${JSON.stringify(found, null, 2)}\n`);
  for (const [k, v] of Object.entries(found)) expect(v, k).toEqual([]);
});

test("SH-11: beside the inspector in a 1280 px window, a toast never lies over the controls", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const engine = await startEngine({ ...workspace(), port: 8364, ui: DIST });
  try {
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.goto(engine.console());
    await expect(page.getByText("Engine connection: live")).toBeVisible();
    await page.keyboard.press("i");
    const panel = page.getByRole("complementary", { name: /→|Inspector/ });
    await expect(panel).toBeVisible();
    // A toast: the style, moved by keys.
    const style = page.getByRole("slider", { name: /Style/ });
    await style.focus();
    await page.keyboard.press("ArrowRight");
    await page.keyboard.press("ArrowRight");
    const toasts = page.getByRole("log", { name: "Notifications" }).locator(":scope > *");
    await expect(toasts.first()).toBeVisible({ timeout: 10_000 });
    await page.mouse.move(400, 300);
    const steer = page.getByRole("group", { name: "Steer" });
    const controls = [
      style,
      steer.getByRole("button", { name: /^Not this one/ }),
      steer.getByRole("button", { name: /^Technique/ }),
      page.getByRole("button", { name: "Skip", exact: true }),
    ];
    const boxes = await toasts.evaluateAll((els) =>
      els.map((e) => {
        const b = e.getBoundingClientRect();
        return { x: b.left, y: b.top, w: b.width, h: b.height };
      }),
    );
    const report: Record<string, unknown> = { toasts: boxes, controls: {} };
    const wrong: string[] = [];
    for (const c of controls) {
      const b = await c.boundingBox();
      if (!b) throw new Error("a control is not drawn");
      const name = (await c.getAttribute("aria-label")) ?? (await c.textContent()) ?? "";
      (report.controls as Record<string, unknown>)[name] = b;
      // Inside the window, under no toast, and the control itself takes a click at its centre.
      if (b.x < 0 || b.x + b.width > 1280) wrong.push(`${name} outside the window`);
      for (const t of boxes) {
        const apart =
          t.x + t.w <= b.x || b.x + b.width <= t.x || t.y + t.h <= b.y || b.y + b.height <= t.y;
        if (!apart) wrong.push(`${name} under a toast`);
      }
      const hit = await c.evaluate((el) => {
        const r = el.getBoundingClientRect();
        const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
        return top !== null && (el.contains(top) || top.contains(el));
      });
      if (!hit) wrong.push(`${name} does not take a click`);
    }
    await page.screenshot({ path: join(SHOTS, "sh11-toast-beside-inspector-1280x720.png") });
    writeFileSync(
      join(OUT, "sh11-toast.json"),
      `${JSON.stringify({ ...report, wrong }, null, 2)}\n`,
    );
    expect(wrong).toEqual([]);
  } finally {
    await engine.stop();
  }
});

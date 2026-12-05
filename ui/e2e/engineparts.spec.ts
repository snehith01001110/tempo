// What the show draws from the engine's M10 work (SH-10), as frozen frames of the kit's
// `#/mock/show` on recorded fixture songs: the song recorded with its stems alone (its sung
// lines on the spine, the build and the drop named ahead, the four zones), a blend into it, and
// a loop (its repeat marks on the road, and the mix panel saying which pass plays); and the
// second half's clips (a tease to the right that leaves again, a mashup's voice laid over the
// other song, its caption). Frames go to
// `test-results/screens/show/sh10-*.png` to be looked at; each is checked for text over text or
// out of the window, and the sung frames for the vocals' colour on the spine.
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, type Page, test } from "@playwright/test";
import { startEngine, workspace } from "./engine.ts";
import { type Image, readPng } from "./png.ts";
import { faults, textBoxes } from "./text.ts";

const KIT_DIST = process.env.DJ_UI_KIT_DIST ?? join(import.meta.dirname, "..", "dist-kit");
const OUT = join(import.meta.dirname, "..", "test-results");
const SHOTS = join(OUT, "screens", "show");
const SIZES = [
  { width: 1280, height: 720, ratio: 1 },
  { width: 1440, height: 900, ratio: 1 },
  { width: 1728, height: 1117, ratio: 2 },
] as const;

type Book = { engine: { name: string; story: string; at: number }[] };

async function open(page: Page, url: string, query: string) {
  await page.goto("about:blank");
  await page.goto(`${url}/${query}#/mock/show`);
  await page.waitForFunction(() => (window.__djShow?.frames ?? 0) >= 1, null, { timeout: 15_000 });
  await page.waitForTimeout(250);
}

/** Share of pixels in the vocals' lane colour (#ffd166, warm yellow), against all. */
function vocalShare(img: Image): number {
  let n = 0;
  for (let i = 0; i < img.width * img.height; i++) {
    const r = img.data[i * 4] ?? 0;
    const g = img.data[i * 4 + 1] ?? 0;
    const b = img.data[i * 4 + 2] ?? 0;
    if (r > 150 && g > 0.65 * r && g < 0.95 * r && b < 0.6 * g) n++;
  }
  return n / (img.width * img.height);
}

test("SH-10 frames: the song with stems, its sung lines, events ahead, a loop; no overlaps", async ({
  browser,
}) => {
  test.setTimeout(400_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8347, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  const vocals: Record<string, number> = {};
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
      const renderers = size.width === 1440 ? (["webgl", "canvas"] as const) : (["webgl"] as const);
      for (const renderer of renderers) {
        for (const f of book.engine) {
          await open(page, engine.url, `?story=${f.story}&at=${f.at}&hold=1&renderer=${renderer}`);
          await expect(page.locator("[data-renderer]")).toHaveAttribute("data-renderer", renderer);
          const name = `sh10-${f.name}-${renderer}-${tag}`;
          const png = await page.screenshot({ path: join(SHOTS, `${name}.png`) });
          report[name] = [...faults(await textBoxes(page), size.width, size.height)];
          vocals[name] = vocalShare(readPng(png));
        }
      }
      // The console's words over the show: the title block with "stems", the mix panel's loop.
      const story = (n: string) => book.engine.find((f) => f.name === n);
      for (const [n, s] of [
        ["edm-sung", "edm"],
        ["loop-pass-2", "loop"],
        ["loop-ahead", "loop"],
        ["stems-50", "stems"],
        ["mashup-passage", "mashup"],
      ] as const) {
        const f = story(n);
        if (!f) throw new Error(`no frame ${n}`);
        const moments = s === "mashup" ? "&moments=1" : "";
        await open(page, engine.url, `?story=${s}&at=${f.at}&hold=1&hud=1&console=1${moments}`);
        const name = `sh10-now-${n}-${tag}`;
        if (s === "edm")
          await expect(page.getByRole("region", { name: "Now playing" })).toContainText("stems");
        if (n === "loop-pass-2")
          await expect(page.getByRole("region", { name: "The mix" })).toContainText(
            "A repeats 4 beats · 2 of 4",
          );
        if (n === "loop-ahead")
          await expect(page.getByRole("region", { name: "The mix" })).toContainText(
            "A repeats 4 beats ×4",
          );
        // A mashup (SH-10): the caption says whose voice and whose music.
        if (n === "mashup-passage")
          await expect(page.getByRole("region", { name: "Transition" })).toContainText(
            "Voice of pop_hook_first_118 · music of edm_drop_128 · bar 5 of 16",
          );
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = [...faults(await textBoxes(page), size.width, size.height)];
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(
    join(OUT, "sh10-frames.json"),
    `${JSON.stringify({ overlaps: report, vocals }, null, 2)}\n`,
  );
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  // Sung: the spine is lit in the vocals' colour (0.07 to 0.12 % of the window when recorded);
  // the loop, on songs with no stems and no known vocals, has none of it.
  for (const [k, share] of Object.entries(vocals)) {
    if (k.includes("edm-sung")) expect(share, k).toBeGreaterThan(0.0004);
    if (k.includes("-loop-")) expect(share, k).toBeLessThan(0.0001);
    // A tease without its vocal has none; a mashup's voice is a golden spine (0.009 to 0.12 %
    // of the window when recorded).
    if (k.includes("-tease-")) expect(share, k).toBeLessThan(0.0001);
    if (k.includes("-mashup-passage-") && !k.includes("-now-"))
      expect(share, k).toBeGreaterThan(0.00005);
  }
  expect(errors).toEqual([]);
});

type WordBook = { words: { name: string; story: string; at: number }[] };

test("SH-10 third part: techniques in words on the console and in the inspector; no overlaps", async ({
  browser,
}) => {
  test.setTimeout(300_000);
  mkdirSync(SHOTS, { recursive: true });
  const engine = await startEngine({ home: workspace().home, port: 8348, ui: KIT_DIST });
  const errors: string[] = [];
  const report: Record<string, string[]> = {};
  // What each frame must say: the caption's words before the gate, the mix panel's while it runs.
  const says: Record<string, { region: string; text: string }> = {
    "why-echo": {
      region: "What the DJ is doing",
      text: "Echo out over 4 bars: a ½-beat echo ringing 1 bar",
    },
    "why-tease": {
      region: "What the DJ is doing",
      text: "Tease and recall: 4 bars of the next song's hook without its voice, 16 bars ahead",
    },
    "why-mashup": {
      region: "What the DJ is doing",
      text: "Mashup passage: the next song's voice over this song's music for 8 bars",
    },
    "why-wash": {
      region: "What the DJ is doing",
      text: "Reverb wash: this song washed out over 8 beats",
    },
    "why-brake": { region: "What the DJ is doing", text: "Brake to a stop: over 2 beats" },
    "mix-echo": { region: "The mix", text: "a ½-beat echo ringing 1 bar" },
    "mix-tease": { region: "The mix", text: "4 bars of B's hook without its voice, 16 bars ahead" },
    "mix-mashup": { region: "The mix", text: "B's voice over A's music for 8 bars" },
    "mix-wash": { region: "The mix", text: "A washed out over 8 beats" },
    "mix-brake": { region: "The mix", text: "Brake to a stop" },
  };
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
        () => (window as unknown as { __djLookbook: WordBook }).__djLookbook,
      );
      const tag = `${size.width}x${size.height}`;
      for (const f of book.words) {
        await open(
          page,
          engine.url,
          `?story=${f.story}&at=${f.at}&hold=1&hud=1&console=1&moments=1`,
        );
        const want = says[f.name];
        if (want)
          await expect(page.getByRole("region", { name: want.region })).toContainText(want.text);
        const name = `sh10-words-${f.name}-${tag}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        report[name] = [...faults(await textBoxes(page), size.width, size.height)];
      }
      // The inspector: the name with its parameters, what was chosen in a sentence, the style.
      for (const story of ["mashup", "tease", "wash"] as const) {
        await open(page, engine.url, `?story=${story}&at=60&hold=1&moments=1&inspect=next`);
        const tech = page.getByRole("region", { name: "The technique" });
        await expect(tech).toContainText(
          story === "mashup"
            ? "The new song's voice over the old song's music for 8 bars."
            : story === "tease"
              ? "4 bars of the new song's hook without its voice, 16 bars ahead."
              : "The old song washed out over 8 beats.",
        );
        await expect(page.getByRole("complementary")).toContainText("style 0.50");
        await tech.scrollIntoViewIfNeeded();
        const name = `sh10-words-inspect-${story}-${tag}`;
        await page.screenshot({ path: join(SHOTS, `${name}.png`) });
        // As the inspector's own frames: the words the panel lies over are not counted.
        report[name] = [...faults(await textBoxes(page, true), size.width, size.height)];
      }
      await ctx.close();
    }
  } finally {
    await engine.stop();
  }
  writeFileSync(join(OUT, "sh10-words.json"), `${JSON.stringify({ overlaps: report }, null, 2)}\n`);
  for (const [k, v] of Object.entries(report)) expect(v, k).toEqual([]);
  expect(errors).toEqual([]);
});

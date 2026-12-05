// Audio first: an open console must not disturb the engine. Two runs of equal length on the
// silent virtual device, one with no browser page and one with the console (the show, SH-11)
// and the room display open, compared on the engine's own metrics.
//
// A smoke test only. The mock device is a sleeping thread, not CoreAudio, and render p99 is a
// log2 bucket edge since start (it hides anything short of a doubling), so the check uses
// underruns and the longest block render time. The real check, on a sound card, is on
// docs/ui/visual-checklist.md.
import { loadavg } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { metrics, startEngine, workspace } from "./engine.ts";

const DIST = process.env.DJ_UI_DIST ?? join(import.meta.dirname, "..", "dist");
const SECONDS = Number(process.env.AUDIO_CHECK_S ?? 60);

// Chromium draws the show on the GPU through Metal on a Mac (playwright.config.ts).

test(`an open console and display do not disturb the engine (${SECONDS} s each)`, async ({
  page,
  context,
}) => {
  test.setTimeout((SECONDS * 2 + 120) * 1000);

  const quiet = await startEngine({ ...workspace(), port: 7983, ui: DIST });
  await new Promise((r) => setTimeout(r, SECONDS * 1000));
  const alone = await metrics(quiet.url);
  await quiet.stop();

  const watched = await startEngine({ ...workspace(), port: 7984, ui: DIST });
  await page.goto(watched.console());
  await expect(page.getByText("Engine connection: live")).toBeVisible();
  // The room display too, drawing its waveform every frame (HU-21).
  const [display] = await Promise.all([
    context.waitForEvent("page"),
    page.getByRole("button", { name: "Open display" }).click(),
  ]);
  await display.setViewportSize({ width: 1920, height: 1080 });
  await page.waitForTimeout(SECONDS * 1000);
  const open = await metrics(watched.url);
  await watched.stop();

  const report = {
    alone: {
      xruns: alone.dj_xruns_total,
      render_max_us: alone.dj_render_max_microseconds,
      render_p99_us: alone.dj_render_p99_microseconds,
    },
    with_page: {
      xruns: open.dj_xruns_total,
      render_max_us: open.dj_render_max_microseconds,
      render_p99_us: open.dj_render_p99_microseconds,
    },
    budget_us: open.dj_block_budget_microseconds,
    // SH-11: the longest block with the show open, against the run with no browser.
    ratio: Number(
      (
        (open.dj_render_max_microseconds ?? 0) / Math.max(1, alone.dj_render_max_microseconds ?? 0)
      ).toFixed(2),
    ),
    load: loadavg().map((l) => Number(l.toFixed(1))),
  };
  await test
    .info()
    .attach("metrics", { body: JSON.stringify(report, null, 2), contentType: "application/json" });
  process.stdout.write(`${JSON.stringify(report)}\n`);

  // Shared CI machines cannot hold real time even with no browser at all (measured on GitHub's
  // macOS runner: 2 underruns and a 10.7 ms block with no page open), so a comparison there
  // says nothing about the UI. CI sets AUDIO_CHECK_ENFORCE=0 and keeps the numbers as a report.
  if (process.env.AUDIO_CHECK_ENFORCE === "0") {
    test
      .info()
      .annotations.push({ type: "audio (report only)", description: JSON.stringify(report) });
    return;
  }
  expect(alone.dj_xruns_total).toBe(0);
  expect(open.dj_xruns_total).toBe(0);
  const budget = open.dj_block_budget_microseconds ?? 0;
  const before = alone.dj_render_max_microseconds ?? 0;
  const after = open.dj_render_max_microseconds ?? 0;
  // "Not meaningfully above": within 1.5 times the quiet run (SH-11; twice before it), or a
  // quarter-millisecond of scheduling noise when the quiet run's worst is that small, and
  // always inside the real-time budget of a block. The ratio itself is in the report.
  expect(after).toBeLessThanOrEqual(Math.max(1.5 * before, before + 250));
  expect(after).toBeLessThan(budget);
});

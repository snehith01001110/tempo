// The development build in mock mode (SH-01): `VITE_MOCK=1 npm run dev` shows the screens with
// no page error. React's StrictMode runs effects twice there, which once left the screens
// blank ("Channel is closed"). No engine is needed: mock mode replays a recorded set.
import { type ChildProcess, spawn } from "node:child_process";
import { join } from "node:path";
import { expect, test } from "@playwright/test";

const UI = join(import.meta.dirname, "..");
const PORT = 7990;

async function startVite(): Promise<{ url: string; child: ChildProcess }> {
  const child = spawn(
    process.execPath,
    [join(UI, "node_modules", "vite", "bin", "vite.js"), "--port", String(PORT), "--strictPort"],
    { cwd: UI, env: { ...process.env, VITE_MOCK: "1" }, stdio: ["ignore", "pipe", "pipe"] },
  );
  let out = "";
  child.stdout?.on("data", (d) => {
    out += String(d);
  });
  child.stderr?.on("data", (d) => {
    out += String(d);
  });
  const url = `http://localhost:${PORT}`;
  const deadline = Date.now() + 60_000;
  for (;;) {
    try {
      if ((await fetch(url)).ok) return { url, child };
    } catch {
      // Not listening yet.
    }
    if (child.exitCode !== null) throw new Error(`vite exited:\n${out}`);
    if (Date.now() > deadline) throw new Error(`vite did not start in 60 s:\n${out}`);
    await new Promise((r) => setTimeout(r, 250));
  }
}

test("the development build in mock mode shows every screen with no page error", async ({
  page,
}) => {
  test.setTimeout(120_000);
  const { url, child } = await startVite();
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error" && /closed/i.test(m.text())) errors.push(m.text());
  });
  try {
    await page.goto(`${url}/`);
    await expect(page.getByText("Engine connection: live")).toBeVisible({ timeout: 30_000 });
    await expect(page.getByRole("button", { name: "Open display" })).toBeVisible();
    for (const route of ["library", "log", "health", "display"]) {
      await page.goto(`${url}/#/${route}`);
      await page.reload();
      await expect(page.locator("#root")).not.toBeEmpty();
      await page.waitForTimeout(1500);
    }
    await expect(page.locator("[data-scene]")).toBeVisible();
  } finally {
    child.kill("SIGTERM");
  }
  expect(errors).toEqual([]);
});

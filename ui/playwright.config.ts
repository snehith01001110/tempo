import { defineConfig } from "@playwright/test";

// End-to-end tests against the real `dj serve` (UI-18). Each test starts its own engine on its
// own port, so tests run one at a time: they share the CPU with a real-time renderer.
export default defineConfig({
  testDir: "e2e",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 180_000,
  expect: { timeout: 15_000 },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : [["list"]],
  use: {
    browserName: "chromium",
    viewport: { width: 1280, height: 800 },
    colorScheme: "dark",
    trace: "retain-on-failure",
  },
});

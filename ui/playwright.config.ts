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
    viewport: { width: 1280, height: 800 },
    colorScheme: "dark",
    trace: "retain-on-failure",
  },
  projects: [
    // The console and the display draw the show's WebGL (SH-04). The browser on the DJ Mac
    // draws it on the GPU; headless Chromium draws it in software (SwiftShader) unless told
    // otherwise, which takes the CPU from the engine and the page: on CI's three cores the
    // tests with the show missed moments a few seconds long. On a Mac, ask for the GPU
    // through Metal, as the show's own budget test does (ADR 0031).
    {
      name: "chromium",
      use: {
        browserName: "chromium",
        launchOptions: { args: process.platform === "darwin" ? ["--use-angle=metal"] : [] },
      },
    },
    // The app shows the console in a WKWebView (RL-06, ADR 0040): WebKit runs the console's
    // flow and the show's frozen frames too. Its screenshots go under `screens/webkit/`.
    {
      name: "webkit",
      use: { browserName: "webkit" },
      testMatch: ["console.spec.ts", "showscreen.spec.ts"],
    },
  ],
});

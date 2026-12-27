import { defineConfig } from "@playwright/test";

/** Each worker runs its own engine on its own port and home (tests/e2e/fixtures.ts). */
export default defineConfig({
  testDir: "tests/e2e",
  fullyParallel: true,
  workers: process.env.CI ? 2 : 4,
  timeout: 30_000,
  expect: { timeout: 7_000 },
  reporter: [["list"]],
  use: {
    trace: "retain-on-failure",
    timezoneId: "Asia/Kolkata",
    locale: "en-IN",
    // Colours are measured on what stands still, not on a window halfway through fading in.
    contextOptions: { reducedMotion: "reduce" },
  },
});

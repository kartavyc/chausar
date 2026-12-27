import { defineConfig } from "@playwright/test";

/** Pictures of real screens to look at, and what axe finds on them. See docs/handover/ui.md. */
export default defineConfig({
  testDir: ".",
  workers: 2,
  timeout: 120_000,
  outputDir: "../../test-results/look",
  reporter: [["list"]],
  use: { timezoneId: "Asia/Kolkata", locale: "en-IN" },
});

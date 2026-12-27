/**
 * Photographs the job-search numbers with the invented people of the careers tests: the screen, the
 * people behind a step, and a weekly report as the person gets it. 1440 and 390 wide, light and
 * dark, English and Hindi; what axe finds goes into axe.txt. Look at every picture.
 */
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { waiting } from "../e2e/careers-story";
import { expect, test } from "../e2e/fixtures";

const out = process.env.OUT ?? new URL("../../test-results/careers-numbers", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`careers numbers ${language} ${colorScheme}`, async ({ page, app }) => {
      mkdirSync(out, { recursive: true });
      const ws = await app.workspace("Switchkar numbers");
      const ready = await waiting(app.call, ws);
      await waiting(app.call, ws, "told", { name: "Meera Iyer", phone: "+91 98450 11202" });
      await app.call("careers.report", { candidate_id: ready.person }, ws);
      await page.context().addInitScript((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/careers/numbers", ws);
      const shoot = async (name: string, w: number) => {
        await page.waitForTimeout(500);
        const file = `${name}-${w}-${colorScheme}-${language}`;
        await page.screenshot({ path: join(out, `${file}.png`), fullPage: true });
        expect.soft(await page.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(w);
        const { violations } = await new AxeBuilder({ page })
          .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
          .analyze();
        appendFileSync(join(out, "axe.txt"), `${file}: ${violations.length} findings\n`);
        for (const v of violations)
          appendFileSync(
            join(out, "axe.txt"),
            `  ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}\n`,
          );
      };
      const panel = () => page.getByRole("complementary").or(page.getByRole("dialog")).last();
      for (const [w, h] of widths) {
        await page.setViewportSize({ width: w, height: h });
        await page.goto(`${app.url}/careers/numbers`);
        await expect(
          page
            .getByRole("main")
            .getByText(/2 of 2|2 में से 2/)
            .first(),
        ).toBeVisible();
        await shoot("careers-numbers", w);
        await page
          .getByRole("main")
          .getByRole("listitem")
          .filter({ hasText: /2 of 2|2 में से 2/ })
          .first()
          .getByRole("button")
          .click();
        await expect(panel().getByText("Meera Iyer")).toBeVisible();
        await shoot("careers-numbers-step", w);
        await page.goto(`${app.url}/careers/numbers`);
        await page.getByRole("main").getByRole("button", { name: "Aarav Kulkarni" }).click();
        await expect(panel().getByText(/Your week/)).toBeVisible();
        await shoot("careers-numbers-report", w);
      }
    });

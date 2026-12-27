/**
 * Photographs screens of a filled workspace at 1440, 1024 and 390, in light and dark, English and
 * Hindi, and prints what axe finds. Look at every picture; a test cannot see an ugly screen.
 *
 *   LOOK="/ /permissions" OUT=/tmp/shots npx playwright test -c tests/look/playwright.config.ts
 */
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "../e2e/fixtures";
import { seedKernel } from "../e2e/engine";
import { seedConnect } from "./connect-seed";
import { seedServers } from "./servers-seed";

const paths = (
  process.env.LOOK ??
  "/ /chat /approvals /permissions /settings /settings/ai /agents /connections /inbox /calendar"
).split(" ");
const out = process.env.OUT ?? new URL("../../test-results/pictures", import.meta.url).pathname;
const sizes = [
  [1440, 900],
  [1024, 768],
  [390, 844],
] as const;

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`${language} ${colorScheme}`, async ({ page, app }) => {
      await seedKernel(app.home, app.call);
      const all = (await app.call("workspaces.list")) as { id: string; name: string }[];
      const ws = all.findLast((w) => w.name === "Kaveri Dental Studio")?.id ?? "";
      const stand = process.env.LOOK_CONNECT
        ? await seedConnect(app.call, ws, app.home)
        : { stop: () => {}, meera: "", mcp: "", order: "" };
      const servers = process.env.LOOK_SERVERS ? await seedServers(app.call, app.url) : { stop: () => {} };
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/", all.findLast((w) => w.name === "Kaveri Dental Studio")?.id);
      await page.evaluate((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      for (const path of paths) {
        await page.goto(app.url + path.replace(":meera", stand.meera).replace(":mcp", stand.mcp));
        for (const [width, height] of sizes) {
          await page.setViewportSize({ width, height });
          await page.waitForTimeout(700);
          const name = `${path.replace(/[^a-z0-9]+/gi, "-").slice(1) || "home"}-${width}-${colorScheme}-${language}`;
          await page.screenshot({ path: join(out, `${name}.png`) });
          // Nothing may be wider than the window.
          expect.soft(await page.evaluate(() => document.body.scrollWidth), name).toBeLessThanOrEqual(width);
          const { violations } = await new AxeBuilder({ page })
            .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
            .analyze();
          for (const v of violations)
            console.log(
              `${name}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`,
            );
        }
      }
      stand.stop();
      servers.stop();
    });

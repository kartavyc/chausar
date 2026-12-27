/**
 * Pictures of what the engine says, read in Hindi: an error beside a field, a state that blocks, an
 * approval and the activity list, at 1440 and 390. Look at every picture.
 *
 *   OUT=../docs/verification/hindi npx playwright test -c tests/look/playwright.config.ts said.spec.ts
 */
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { KEYS, test } from "../e2e/fixtures";
import { seedKernel } from "../e2e/engine";

const out = process.env.OUT ?? new URL("../../test-results/hindi", import.meta.url).pathname;
const sizes = [
  [1440, 900],
  [390, 844],
] as const;
const hindi = (page: Page) =>
  page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
const shoot = async (page: Page, name: string) => {
  for (const [width, height] of sizes) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(500);
    await page.screenshot({ path: join(out, `${name}-${width}.png`) });
  }
};

test("a wrong key and a key with no credit, in Hindi", async ({ page, fresh }) => {
  await hindi(page);
  await fresh.open(page);
  await page
    .getByRole("button", { name: /OpenAI/ })
    .first()
    .click();
  const key = page.getByRole("dialog").getByRole("textbox").first();
  const connect = page.getByRole("dialog").getByRole("button").last();
  await key.fill(KEYS.wrong);
  await connect.click();
  await page.waitForTimeout(1200);
  await shoot(page, "error-wrong-key");
  await key.fill(KEYS.noCredit);
  await connect.click();
  await page.waitForTimeout(1200);
  await shoot(page, "error-no-credit");
});

test("an approval and the activity list, in Hindi", async ({ page, app }) => {
  await seedKernel(app.home, app.call);
  const all = (await app.call("workspaces.list")) as { id: string; name: string }[];
  const ws = all.findLast((w) => w.name === "Kaveri Dental Studio")?.id;
  await hindi(page);
  await app.open(page, "/approvals", ws);
  await shoot(page, "approvals");
  await page.goto(app.url + "/activity");
  await shoot(page, "activity");
  await page.goto(app.url + "/permissions");
  await shoot(page, "permissions");
});

/**
 * Photographs the customers, money and dashboards screens, every dialog on the way, at 1440 and 390
 * wide, light and dark, English and Hindi, and prints what axe finds. Invented people, a throwaway
 * engine. Look at every picture.
 *
 *   OUT=/tmp/shots npx playwright test -c tests/look/playwright.config.ts business.spec.ts
 */
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";
import { type Seen, seedBusiness } from "./business.seed";

const out = process.env.OUT ?? new URL("../../test-results/business", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`business ${language} ${colorScheme}`, async ({ page, app }) => {
      const ws = await app.workspace("Kaveri Dental Studio");
      const empty = await app.workspace("Empty Shop");
      const s: Seen = await seedBusiness(app.call, ws);
      await page.context().addInitScript((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/", ws);
      const other = await page.context().newPage();
      await app.open(other, "/", empty);
      const shoot = async (on: Page, name: string, w: number) => {
        await on.waitForTimeout(500);
        const file = `${name}-${w}-${colorScheme}-${language}`;
        await on.screenshot({ path: join(out, `${file}.png`) });
        expect.soft(await on.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(w);
        const { violations } = await new AxeBuilder({ page: on })
          .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
          .analyze();
        appendFileSync(join(out, "axe.txt"), `${file}: ${violations.length} findings\n`);
        for (const v of violations)
          appendFileSync(
            join(out, "axe.txt"),
            `  ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}\n`,
          );
      };
      /** Opens `path` at each width, does `act`, photographs. `act` gets which width it is (0 wide, 1 narrow). */
      const scene = async (name: string, path: string, act?: (i: number) => Promise<void>, on = page) => {
        for (const [i, [w, h]] of widths.entries()) {
          await on.setViewportSize({ width: w, height: h });
          await on.goto(app.url + path);
          await on.waitForTimeout(400);
          await act?.(i);
          await shoot(on, name, w);
        }
      };
      const cust = (i: number) => s.customers[i] as string;
      const press = (name: string | RegExp) => page.getByRole("button", { name }).first();
      const word = (en: string, hi: string) => (language === "hi" ? hi : en);

      // Lists
      await scene("customers", "/customers");
      await scene("customers-search-none", "/customers?q=zzzz");
      await scene("customers-empty", "/customers", undefined, other);
      await scene("money-empty", "/money", undefined, other);
      await scene("dashboards-empty", "/dashboards", undefined, other);
      await scene("money", "/money");
      await scene("money-payments", "/money?view=payment");
      await scene("dashboards", "/dashboards");

      await scene("customer-add", "/customers", async () => {
        await page.getByRole("button", { name: /Add a customer|ग्राहक जोड़ें/ }).click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      // A customer, and what its buttons do
      await scene("customer", `/customers?panel=customer:${cust(0)}`);
      await scene("customer-missing", "/customers?panel=customer:cust_doesnotexist");
      await scene("customer-action-confirm", `/customers?panel=customer:${cust(1)}`, async () => {
        await press(/Add a follow-up note/).click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });

      // Forget this person
      await scene("forget-preview", `/customers?panel=customer:${cust(3)}`, async (i) => {
        await page.goto(`${app.url}/customers?panel=customer:${cust(i === 0 ? 3 : 5)}`);
        await (i === 0 ? page.locator("aside[aria-label]") : page.getByRole("dialog"))
          .getByRole("button", { name: /More|और/ })
          .click();
        await page.getByRole("menuitem").first().click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("forget-kept", `/customers`, async (i) => {
        await page.goto(`${app.url}/customers?panel=customer:${cust(i === 0 ? 1 : 2)}`);
        await (i === 0 ? page.locator("aside[aria-label]") : page.getByRole("dialog"))
          .getByRole("button", { name: /More|और/ })
          .click();
        await page.getByRole("menuitem").first().click();
        await page
          .getByRole("dialog")
          .getByRole("button")
          .filter({ hasText: /Forget them|भूल/ })
          .click();
        await expect(page.getByRole("dialog").locator("li").first()).toBeVisible();
      });

      // An invoice from draft to credited
      const inv = s.invoices;
      await scene("invoice-draft", `/money?panel=invoice:${inv.draft}`);
      await scene("invoice-issue-confirm", `/money?panel=invoice:${inv.draft}`, async () => {
        await page.getByRole("button", { name: /^(Issue|जारी करें)$/ }).click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("invoice-issued", `/money?panel=invoice:${inv.issued}`);
      await scene("invoice-pay", `/money?panel=invoice:${inv.issued}`, async () => {
        await page.getByRole("button", { name: /Record a payment|भुगतान दर्ज करें/ }).click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("invoice-part-paid", `/money?panel=invoice:${inv.part}`);
      await scene("invoice-credit-note", `/money?panel=invoice:${inv.paid}`, async () => {
        await page.getByRole("button", { name: /Issue a credit note|क्रेडिट नोट जारी करें/ }).click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("invoice-paid", `/money?panel=invoice:${inv.paid}`);
      await scene("invoice-credited", `/money?panel=invoice:${inv.credited}`);
      await scene("invoice-missing", "/money?panel=invoice:invo_doesnotexist");

      // Dashboards
      await scene("dashboard", `/dashboards/${s.dashboard}`);
      await scene("dashboard-customers", `/dashboards/${s.customerDash}`);
      await scene("dashboard-missing", "/dashboards/dash_doesnotexist");
      await scene("share-look", `/dashboards/${s.dashboard}`, async () => {
        await page
          .getByRole("main")
          .getByRole("button", { name: /^(More|और)$/ })
          .click();
        await page.getByRole("menuitem", { name: /Share a read-only link|सिर्फ़ देखने/ }).click();
        await expect(page.locator("iframe")).toBeVisible();
      });
      // The numbers change between looking and agreeing.
      await scene("share-changed", `/dashboards/${s.dashboard}`, async () => {
        await page
          .getByRole("main")
          .getByRole("button", { name: /^(More|और)$/ })
          .click();
        await page.getByRole("menuitem", { name: /Share a read-only link|सिर्फ़ देखने/ }).click();
        await expect(page.locator("iframe")).toBeVisible();
        await app.call(
          "money.payment_record",
          { invoice: inv.issued, amount_minor: 100_000, method: "cash" },
          ws,
        );
        await page.getByRole("button", { name: /Make a link|लिंक बनाएँ/ }).click();
        await expect(page.getByRole("alert")).toBeVisible();
      });
      await scene("share-looked-again", `/dashboards/${s.dashboard}`, async () => {
        await page
          .getByRole("main")
          .getByRole("button", { name: /^(More|और)$/ })
          .click();
        await page.getByRole("menuitem", { name: /Share a read-only link|सिर्फ़ देखने/ }).click();
        await expect(page.locator("iframe")).toBeVisible();
        await app.call(
          "money.payment_record",
          { invoice: inv.issued, amount_minor: 50_000, method: "cash" },
          ws,
        );
        await page.getByRole("button", { name: /Make a link|लिंक बनाएँ/ }).click();
        await page.getByRole("button", { name: /Look again|फिर देखें/ }).click();
        await expect(page.locator("iframe")).toBeVisible();
      });
      void word;
    });

/** Everything a mouse can do here can be done from the keyboard. */
test("business keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Kaveri Dental Studio");
  const s = await seedBusiness(app.call, ws);
  await app.open(page, "/", ws);
  const reach = async (name: RegExp, tabs = 25) => {
    for (let i = 0; i < tabs; i++) {
      await page.keyboard.press("Tab");
      const hit = await page.evaluate(
        (src) =>
          new RegExp(src).test(
            document.activeElement?.textContent ?? document.activeElement?.getAttribute("aria-label") ?? "",
          ),
        name.source,
      );
      if (hit) return;
    }
    throw new Error(`Could not reach ${name} from the keyboard`);
  };
  // Share, look again, from the keyboard only.
  await page.goto(`${app.url}/dashboards/${s.dashboard}`);
  await page
    .getByRole("main")
    .getByRole("button", { name: /^More$/ })
    .focus();
  await page.keyboard.press("Enter");
  await page.getByRole("menuitem", { name: /Share a read-only link/ }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("iframe")).toBeVisible();
  await app.call(
    "money.payment_record",
    { invoice: s.invoices.issued, amount_minor: 100_000, method: "cash" },
    ws,
  );
  await reach(/^Make a link$/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toContainText("The numbers changed");
  await reach(/^Look again$/);
  await page.keyboard.press("Enter");
  await expect(page.locator("iframe")).toBeVisible();
  await page.keyboard.press("Escape");
  // An action that does more than change its own record: shown first, then gone ahead with.
  await page.goto(`${app.url}/customers?panel=customer:${s.customers[1]}`);
  await page.getByRole("button", { name: "Add a follow-up note" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toContainText("Nothing has happened yet");
  expect(await app.call("objects.query", { type: "note" }, ws)).toMatchObject({ total: 0 });
  await reach(/^Go ahead$/);
  await page.keyboard.press("Enter");
  await expect(page.getByText("Done: Add a follow-up note")).toBeVisible();
  expect(await app.call("objects.query", { type: "note" }, ws)).toMatchObject({ total: 1 });
});

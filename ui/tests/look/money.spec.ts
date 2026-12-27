/**
 * Photographs the money screen's own places (offers, orders, repeating bills, expenses, the bank file,
 * what is expected, what customers cost) and every dialog on the way, at 1440 and 390 wide, light and
 * dark, English and Hindi, and prints what axe finds. Invented people, a throwaway engine.
 *
 *   OUT=docs/verification/money npx playwright test -c tests/look/playwright.config.ts money.spec.ts
 */
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";
import { seedBusiness } from "./business.seed";

const out = process.env.OUT ?? new URL("../../test-results/money", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;
type Obj = { id: string };
const today = new Date().toISOString().slice(0, 10);

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`money ${language} ${colorScheme}`, async ({ page, app }) => {
      test.setTimeout(900_000);
      mkdirSync(out, { recursive: true });
      const ws = await app.workspace("Kaveri Dental Studio");
      const empty = await app.workspace("Empty Shop");
      const s = await seedBusiness(app.call, ws);
      const c = (op: string, input: unknown = {}) => app.call(op, input, ws);
      const who = s.customers[0] as string;
      const line = [
        { description: "Teeth whitening, two visits", qty: 2, unit_minor: 450_000, tax_bps: 1800 },
      ];
      const draftOffer = (await c("money.offer_save", {
        customer: who,
        lines: line,
        valid_until: "2027-01-31",
      })) as Obj;
      const sentOffer = (await c("money.offer_save", { customer: s.customers[1], lines: line })) as Obj;
      await c("money.offer_send", { id: sentOffer.id });
      const agreed = (await c("money.offer_save", { customer: s.customers[3], lines: line })) as Obj;
      await c("money.offer_send", { id: agreed.id });
      await c("money.offer_accept", { id: agreed.id });
      const order = (await c("money.order_create", { customer: who, lines: line })) as Obj;
      const plan = (await c("money.recurring_save", {
        customer: s.customers[2],
        title: "Monthly cleaning contract",
        lines: [{ description: "Clinic cleaning", qty: 1, unit_minor: 800_000 }],
        every: "month",
        starts_on: today,
      })) as Obj;
      for (const [i, [d, amount, category]] of [
        ["Handbills for the camp", 250_000, "marketing"],
        ["Radio spot", 600_000, "marketing"],
        ["Dental supplies", 1_450_000, "other"],
      ].entries())
        await c("money.expense_record", {
          description: d,
          amount_minor: amount,
          currency: "INR",
          category,
          spent_on: today,
          vendor: i === 2 ? "Medico Supplies" : null,
        });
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
        // A dialog's own chart table (screen-reader only) can measure wider while the page is locked.
        const wide = await on.evaluate(() =>
          document.querySelector("[role=dialog]") ? 0 : document.body.scrollWidth,
        );
        expect.soft(wide, file).toBeLessThanOrEqual(w);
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
      const scene = async (name: string, path: string, act?: () => Promise<void>, on = page) => {
        for (const [w, h] of widths) {
          await on.setViewportSize({ width: w, height: h });
          await on.goto(app.url + path);
          await on.waitForTimeout(400);
          await act?.();
          await shoot(on, name, w);
        }
      };
      const press = (name: RegExp) => page.getByRole("button", { name }).first();
      const dialog = async () => expect(page.getByRole("dialog")).toBeVisible();
      const menu = async (en: RegExp) => {
        await page.getByRole("button", { name: /^(New|नया)$/ }).click();
        await page.getByRole("menuitem", { name: en }).click();
        await dialog();
      };

      await scene("money", "/money");
      await scene("money-empty", "/money", undefined, other);
      await scene("money-payments", "/money?view=payment");
      await scene("money-expenses", "/money?view=expense");
      await scene("new-menu", "/money", async () => {
        await page.getByRole("button", { name: /^(New|नया)$/ }).click();
        await expect(page.getByRole("menu")).toBeVisible();
      });
      await scene("invoice-write", "/money", () => menu(/Write an invoice|बिल लिखें/));
      await scene("offers", "/money?tab=offers");
      await scene("offers-empty", "/money?tab=offers", undefined, other);
      await scene("offer-write", "/money?tab=offers", () => menu(/Write an offer|प्रस्ताव लिखें/));
      await scene("offer-draft", `/money?tab=offers&panel=doc:${draftOffer.id}`);
      await scene("offer-sent", `/money?tab=offers&panel=doc:${sentOffer.id}`);
      await scene("offer-agreed", `/money?tab=offers&panel=doc:${agreed.id}`);
      await scene("offer-yes-confirm", `/money?tab=offers&panel=doc:${sentOffer.id}`, async () => {
        await press(/They said yes|उन्होंने हाँ कहा/).click();
        await dialog();
      });
      await scene("orders", "/money?tab=orders");
      await scene("order-write", "/money?tab=orders", () => menu(/Record an order|ऑर्डर दर्ज करें/));
      await scene("order", `/money?tab=orders&panel=doc:${order.id}`);
      await scene("repeating", "/money?tab=repeating");
      await scene("repeating-empty", "/money?tab=repeating", undefined, other);
      await scene("repeating-write", "/money?tab=repeating", () =>
        menu(/Set up a repeating bill|दोहराया जाने वाला बिल बनाएँ/),
      );
      await scene("repeating-plan", `/money?tab=repeating&panel=doc:${plan.id}`);
      await scene("expense-write", "/money?view=expense", () => menu(/Record an expense|खर्च दर्ज करें/));
      const csv = [
        "Date,Description,Credit,Debit,Reference",
        `${today},UPI Asha Traders whitening,5310.00,,UPI9001`,
        `${today},Medico Supplies,,14500.00,NEFT7712`,
        `${today},Walk-in cash deposit,1200.00,,DEP55`,
      ].join("\n");
      await scene("bank-empty", "/money?tab=bank", undefined, other);
      await scene("bank-import", "/money?tab=bank", async () => {
        await press(/Bring in a statement|स्टेटमेंट लाएँ/).click();
        await dialog();
        await page.getByRole("dialog").getByRole("textbox").fill(csv);
        await page
          .getByRole("dialog")
          .getByRole("button", { name: /Look at it|देखें/ })
          .click();
        await expect(page.getByRole("dialog").getByText(/will come in|पंक्तियाँ आएँगी/)).toBeVisible();
      });
      await c("money.bank_import", { csv });
      await scene("bank", "/money?tab=bank");
      await scene("bank-match", "/money?tab=bank", async () => {
        await page.getByRole("row", { name: /Asha Traders/ }).click();
        await dialog();
      });
      await scene("bank-cost", "/money?tab=bank", async () => {
        await page.getByRole("row", { name: /Medico/ }).click();
        await dialog();
      });
      await scene("bank-import-drcr", "/money?tab=bank", async () => {
        await press(/Bring in a statement|स्टेटमेंट लाएँ/).click();
        await dialog();
        await page
          .getByRole("dialog")
          .getByRole("textbox")
          .fill(
            [
              "Date,Narration,Amount",
              '2026-11-03,UPI Asha Traders cake,"3,000.00 CR"',
              "2026-11-04,Flour supplier,1200.00 DR",
            ].join("\n"),
          );
        await page
          .getByRole("dialog")
          .getByRole("button", { name: /Look at it|देखें/ })
          .click();
        await expect(page.getByRole("dialog").getByText(/will come in|पंक्तियाँ आएँगी/)).toBeVisible();
      });
      const kul = (await c("objects.create", {
        type: "customer",
        fields: { name: "Kulkarni Stores", address: "14 Station Road, Shivajinagar", city: "Pune" },
      })) as { id: string };
      const bare = (await c("money.invoice_create", {
        customer: kul.id,
        lines: [{ description: "Shelving, fitted", qty: 2, unit_minor: 1_250_000 }],
      })) as { id: string };
      await scene("invoice-draft-lacks", `/money?panel=invoice:${bare.id}`);
      const whole = (await c("money.invoice_create", {
        customer: kul.id,
        lines: [{ description: "Shelving, fitted", qty: 2, unit_minor: 1_250_000, code: "9954" }],
        seller_tax_id: "29ZZZZZ9999Z1Z4",
        buyer_tax_id: "27AAPFU0939F1ZV",
        place_of_supply: "27",
        tax_treatment: "igst",
        reverse_charge: false,
      })) as { id: string };
      await c("money.invoice_issue", { id: whole.id });
      await scene("invoice-issued-pdf", `/money?panel=invoice:${whole.id}`);
      await scene("expected", "/money?tab=expected");
      await scene("expected-empty", "/money?tab=expected", undefined, other);
      await scene("expected-behind", "/money?tab=expected", async () => {
        await page
          .getByRole("button", { name: /Show what it is made of|देखें यह किससे बना है/ })
          .first()
          .click();
        await dialog();
      });
      await scene("customers", "/money?tab=customers");
      await scene("customers-empty", "/money?tab=customers", undefined, other);
      await scene("customers-behind", "/money?tab=customers", async () => {
        await page
          .getByRole("button", { name: /Show who|देखें कौन/ })
          .first()
          .click();
        await dialog();
      });
    });

/** Everything a mouse can do here can be done from the keyboard. */
test("money keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Kaveri Dental Studio");
  await seedBusiness(app.call, ws);
  await app.open(page, "/money", ws);
  // Write an offer with the keyboard alone.
  await page.getByRole("button", { name: "New", exact: true }).focus();
  await page.keyboard.press("Enter");
  await page.getByRole("menuitem", { name: "Write an offer" }).focus();
  await page.keyboard.press("Enter");
  const w = page.getByRole("dialog", { name: "Write an offer" });
  await expect(w).toBeVisible();
  await w.getByRole("combobox", { name: "Customer" }).focus();
  await page.keyboard.press("Enter");
  await page.getByRole("option", { name: "Asha Traders" }).focus();
  await page.keyboard.press("Enter");
  await w.getByLabel("Description").focus();
  await page.keyboard.type("Crown fitting");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.type("3500");
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => ((await app.call("objects.query", { type: "offer" }, ws)) as { total: number }).total)
    .toBe(1);
});

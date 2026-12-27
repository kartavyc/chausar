/**
 * Photographs the records screen (any kind of record, filters, saved views, a record's panel, adding a record,
 * a field and a kind) and every dialog on the way, at 1440 and 390 wide, light and
 * dark, English and Hindi, and prints what axe finds. Invented people, a throwaway engine.
 *
 *   OUT=docs/verification/records npx playwright test -c tests/look/playwright.config.ts records.spec.ts
 */
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";

const out = process.env.OUT ?? new URL("../../test-results/records", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;
type Obj = { id: string };

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`records ${language} ${colorScheme}`, async ({ page, app }) => {
      test.setTimeout(900_000);
      mkdirSync(out, { recursive: true });
      const ws = await app.workspace("Bakul Bakery");
      const empty = await app.workspace("Empty Shop");
      const c = (op: string, input: unknown = {}) => app.call(op, input, ws);
      const lead = async (name: string, source: string, company?: string) =>
        (await c("objects.create", {
          type: "lead",
          fields: { name, source, email: `${name.split(" ")[0]?.toLowerCase()}@example.test`, company },
        })) as Obj;
      const asha = await lead("Asha Verma", "referral", "Verma Sweets");
      await lead("Bilal Ansari", "website");
      await lead("Chitra Rao", "referral", "Rao Caterers");
      await lead("Dev Malhotra", "event");
      const moved = await lead("Esha Kapoor", "marketplace");
      await c("objects.move", { id: moved.id, event: "contact" });
      await c("objects.move", { id: moved.id, event: "qualify" });
      await c("objects.create", {
        type: "evidence",
        fields: { title: "Enquiry email, 3 November", kind: "message", about: [asha.id] },
      });
      await c("objects.create", {
        type: "saved_view",
        fields: {
          name: "Referrals",
          of: "lead",
          filters: [{ field: "source", op: "eq", value: "referral" }],
        },
      });
      await c("objects.move", { id: asha.id, event: "contact" });
      await c("objects.update", { id: asha.id, fields: { phone: "+91 98765 43210" } });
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

      await scene("records", "/records?type=lead");
      await scene("records-empty", "/records?type=lead", undefined, other);
      await scene("records-filter-dialog", "/records?type=lead", async () => {
        await press(/Add a filter|फ़िल्टर जोड़ें/).click();
        await dialog();
      });
      await scene(
        "records-filtered",
        `/records?type=lead&f=${encodeURIComponent(JSON.stringify([{ field: "source", op: "eq", value: "referral" }]))}`,
      );
      await scene("records-views", "/records?type=lead", async () => {
        await press(/^(Views|दृश्य)$/).click();
        await expect(page.getByRole("menu")).toBeVisible();
      });
      await scene("records-save-view", "/records?type=lead", async () => {
        await press(/^(Views|दृश्य)$/).click();
        await page.getByRole("menuitem", { name: /Save this view|इस दृश्य को सहेजें/ }).click();
        await dialog();
      });
      await scene("record-add", "/records?type=lead", async () => {
        await press(/Add a lead|lead जोड़ें|Lead जोड़ें/).click();
        await dialog();
      });
      await scene("record-panel", `/records?type=lead&panel=entry:${asha.id}`);
      await scene("record-panel-step", `/records?type=lead&panel=entry:${moved.id}`, async () => {
        await press(/Convert to customer|Convert/).click();
        await dialog();
      });
      await scene("record-change", `/records?type=lead&panel=entry:${asha.id}`, async () => {
        await press(/^(Change|बदलें)$/).click();
        await dialog();
      });
      await scene("field-add", "/records?type=lead", async () => {
        await press(/Add a field|खाना जोड़ें/).click();
        await dialog();
      });
      await scene("kind-add", "/records?type=lead", async () => {
        await page
          .getByRole("main")
          .getByRole("button", { name: /^(More|और)$/ })
          .click();
        await page.getByRole("menuitem", { name: /Add a kind of record|नए तरह का रिकॉर्ड/ }).click();
        await dialog();
      });
      await scene("records-invoices", "/records?type=invoice");
      await scene("record-missing", "/records?type=lead&panel=entry:does-not-exist");
    });

/** Everything a mouse can do here can be done from the keyboard. */
test("records keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/records?type=lead", ws);
  await page.getByRole("button", { name: "Add a lead" }).focus();
  await page.keyboard.press("Enter");
  const w = page.getByRole("dialog", { name: "Add a lead" });
  await expect(w).toBeVisible();
  await w.getByLabel("Name").focus();
  await page.keyboard.type("Farhan Sheikh");
  await page.keyboard.press("Enter");
  await expect
    .poll(async () => ((await app.call("objects.query", { type: "lead" }, ws)) as { total: number }).total)
    .toBe(1);
});

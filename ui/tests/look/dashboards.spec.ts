/**
 * Photographs the dashboards (the list, asking in words, the ready-made ones for sales, conversion, agent work,
 * AI usage, margins and workflows, a widget's options, changing it, watching a number, comments and earlier
 * versions) at 1440 and 390 wide, light and dark, English and Hindi, and prints what axe finds. Invented
 * people, a throwaway engine.
 *
 *   OUT=docs/verification/dashboards npx playwright test -c tests/look/playwright.config.ts dashboards.spec.ts
 */
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";

const out = process.env.OUT ?? new URL("../../test-results/dashboards", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;
type Obj = { id: string };

type D = { id: string; version: number; title: string; pages: object[] };

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`dashboards ${language} ${colorScheme}`, async ({ page, app }) => {
      test.setTimeout(900_000);
      mkdirSync(out, { recursive: true });
      const ws = await app.workspace("Bakul Bakery");
      const empty = await app.workspace("Empty Shop");
      const c = (op: string, input: unknown = {}) => app.call(op, input, ws);
      const ids: string[] = [];
      for (const [name, source] of [
        ["Asha Verma", "referral"],
        ["Bilal Ansari", "website"],
        ["Chitra Rao", "referral"],
        ["Dev Malhotra", "event"],
        ["Esha Kapoor", "marketplace"],
      ] as const)
        ids.push(((await c("objects.create", { type: "lead", fields: { name, source } })) as Obj).id);
      for (const e of ["contact", "qualify", "convert"]) await c("objects.move", { id: ids[0], event: e });
      for (const e of ["contact", "qualify"]) await c("objects.move", { id: ids[1], event: e });
      const who = ((await c("objects.create", { type: "customer", fields: { name: "Asha Traders" } })) as Obj)
        .id;
      const inv = (await c("money.invoice_create", {
        customer: who,
        lines: [{ description: "Cake", qty: 3, unit_minor: 300_000 }],
      })) as Obj;
      await c("money.invoice_issue", { id: inv.id });
      const made: Record<string, string> = {};
      for (const template of ["sales", "conversion", "agents", "ai_usage", "margins", "workflows"])
        made[template] = ((await c("dashboards.from_template", { template })) as D).id;
      const sales = (await c("dashboards.get", { id: made.sales })) as D & { pages: unknown[] };
      await c("dashboards.save", {
        id: made.sales,
        version: sales.version,
        title: "Sales this month",
        pages: sales.pages,
        note: "Renamed",
      });
      await c("dashboards.comment", { id: made.sales, text: "Check the referral numbers on Friday" });
      await page.context().addInitScript((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/", ws);
      const other = await page.context().newPage();
      await app.open(other, "/", empty);
      const shoot = async (on: Page, name: string, w: number) => {
        await on.waitForTimeout(600);
        const file = `${name}-${w}-${colorScheme}-${language}`;
        await on.screenshot({ path: join(out, `${file}.png`) });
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
          await on.waitForTimeout(500);
          await act?.();
          await shoot(on, name, w);
        }
      };
      const dialog = async () => expect(page.getByRole("dialog")).toBeVisible();
      const firstWidgetMenu = async () => {
        await page
          .getByRole("button", { name: /^(About|.* के बारे में)/ })
          .first()
          .click();
        await expect(page.getByRole("menu")).toBeVisible();
      };
      const item = async (name: RegExp) => page.getByRole("menuitem", { name }).first().click();
      const more = () => page.getByRole("main").getByRole("button", { name: /^(More|और)$/ });

      await scene("dashboards", "/dashboards");
      await scene("dashboards-empty", "/dashboards", undefined, other);
      await scene("dashboards-new", "/dashboards", async () => {
        await page.getByRole("button", { name: /New dashboard|नया डैशबोर्ड/ }).click();
        await expect(page.getByRole("menu")).toBeVisible();
      });
      await scene("dashboards-ask", "/dashboards", async () => {
        await page
          .getByRole("textbox")
          .first()
          .fill(language === "en" ? "Leads by source this quarter" : "इस तिमाही के लीड, स्रोत के अनुसार");
      });
      await scene("dashboard-sales", `/dashboards/${made.sales}`);
      await scene("dashboard-conversion", `/dashboards/${made.conversion}`);
      await scene("dashboard-agents", `/dashboards/${made.agents}`);
      await scene("dashboard-ai-usage", `/dashboards/${made.ai_usage}`);
      await scene("dashboard-margins", `/dashboards/${made.margins}`);
      await scene("dashboard-workflows", `/dashboards/${made.workflows}`);
      await scene("widget-options", `/dashboards/${made.sales}`, firstWidgetMenu);
      await scene("widget-change", `/dashboards/${made.sales}`, async () => {
        await firstWidgetMenu();
        await item(/Change it|बदलें/);
        await dialog();
      });
      await scene("widget-watch", `/dashboards/${made.sales}`, async () => {
        await firstWidgetMenu();
        await item(/Watch this number|इस संख्या पर नज़र रखें/);
        await dialog();
      });
      await scene("dashboard-comments", `/dashboards/${made.sales}`, async () => {
        await more().click();
        await item(/Comments|टिप्पणियाँ/);
        await dialog();
      });
      await scene("dashboard-versions", `/dashboards/${made.sales}`, async () => {
        await more().click();
        await item(/Earlier versions|पिछले रूप/);
        await dialog();
      });
    });

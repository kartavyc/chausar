/**
 * Workflows and routines, walked through with the keyboard against a real engine and the stand-in AI:
 * make one, publish it from the editor and from the version list, run it, switch a routine on, let a
 * check fail, undo. Pictures at 1440 and 390, light and dark, English and Hindi, with what axe finds.
 *
 *   CHAUSAR_E2E_PORT=4900 OUT=/tmp/wf npx playwright test -c tests/look/playwright.config.ts workflows
 *
 * Look at every picture: a test cannot see an ugly screen.
 */
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import AxeBuilder from "@axe-core/playwright";
import type { Locator, Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";

const out = process.env.OUT ?? new URL("../../test-results/workflows", import.meta.url).pathname;
const found: string[] = [];

/** Press Tab until this has the focus, as someone without a mouse would. */
async function tabTo(page: Page, target: Locator, most = 80) {
  await expect(target).toBeVisible({ timeout: 10_000 });
  for (let i = 0; i < most; i++) {
    if (await target.evaluate((el) => el === document.activeElement || el.contains(document.activeElement)))
      return;
    await page.keyboard.press("Tab");
  }
  throw new Error(`Tab never reached ${target.toString()}`);
}

async function shoot(page: Page, name: string, look: { scheme: string; language: string }) {
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width, height });
    await page.waitForTimeout(500);
    const file = `${name}-${width}-${look.scheme}-${look.language}`;
    await page.screenshot({ path: join(out, `${file}.png`) });
    expect.soft(await page.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(width);
    const { violations } = await new AxeBuilder({ page })
      .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
      .analyze();
    for (const v of violations)
      found.push(`${file}: ${v.id} (${v.impact}) ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
}

test.afterAll(() => {
  console.log(found.length ? found.join("\n") : "axe found nothing");
});

for (const language of ["en", "hi"])
  for (const scheme of ["light", "dark"] as const)
    test(`workflows ${language} ${scheme}`, async ({ page, app }) => {
      test.setTimeout(300_000);
      const look = { scheme, language };
      const ws = await app.workspace(`Walk ${language} ${scheme}`);
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.setViewportSize({ width: 1440, height: 900 });
      await app.open(page, "/", ws);
      await page.evaluate((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.goto(app.url + "/workflows");
      await expect(page.locator("main").first()).toBeVisible();
      await shoot(page, "01-empty", look);
      const main = page.locator("main").first();
      const words = async (en: string) =>
        language === "en"
          ? en
          : ((await page.evaluate(
              (k) => (window as unknown as { __t?: (k: string) => string }).__t?.(k),
              en,
            )) ?? en);
      void words;

      // Make one: from the list, to an empty one.
      await tabTo(page, page.getByRole("button", { name: /New workflow|नया वर्कफ़्लो/ }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("textbox").first()).toBeFocused();
      await shoot(page, "02-describe", look);
      await tabTo(page, page.getByRole("button", { name: /Start with an empty one|खाली/ }));
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(/\/workflows\/wfl_|\/workflows\/[a-z0-9_]+$/);
      await expect(main.getByText(/Start|शुरू/).first()).toBeVisible();
      await shoot(page, "03-editor-empty", look);

      // A step that thinks, found by typing.
      await tabTo(page, main.getByRole("button", { name: /Add a step|कदम जोड़ें/ }).first());
      await page.keyboard.press("Enter");
      await page.keyboard.type(language === "en" ? "Think" : "सोच");
      await page.keyboard.press("Enter");
      await expect(page.getByRole("textbox", { name: /What to work out|क्या पता करना है/ })).toBeVisible();
      await page.waitForTimeout(300);
      await shoot(page, "04-step-added", look);
      const prompt = page.getByRole("textbox", { name: /What to work out|क्या पता करना है/ });
      await tabTo(page, prompt);
      await page.keyboard.type("Write a two line thank-you note for a customer called Meera.");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Escape");
      await expect(page.getByText(/^Saving$|^सहेज/)).toHaveCount(0);

      // Live from the editor, then run it.
      await tabTo(page, page.getByRole("button", { name: /^Make it live$|^चालू करें$/ }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("button", { name: /^Run it$|^चलाएँ$/ })).toBeVisible();
      await shoot(page, "05-live", look);
      await tabTo(page, page.getByRole("button", { name: /^Run it$|^चलाएँ$/ }));
      await page.keyboard.press("Enter");
      // It says this is a real run, with the start button ready.
      await expect(page.getByRole("dialog").getByRole("button", { name: /^Run it$|^चलाएँ$/ })).toBeFocused();
      await shoot(page, "06-run-dialog", look);
      await page.keyboard.press("Enter");
      await expect(page.getByText(/^Done$|^हो गया$/).first()).toBeVisible({ timeout: 20_000 });
      await shoot(page, "07-run-done", look);

      // What the step wrote, from the list view.
      await tabTo(page, page.getByRole("button", { name: /Show as a list|सूची/ }).first());
      await page.keyboard.press("Enter");
      const thinkRow = main.getByRole("button", { name: /Think it through|सोचकर/ }).first();
      await tabTo(page, thinkRow);
      await page.keyboard.press("Enter");
      await expect(page.getByText("Here is a short answer.").first()).toBeVisible();
      await shoot(page, "08-step-result", look);
      await page.keyboard.press("Escape");

      // A second version, made live from the list of versions.
      await tabTo(page, page.getByRole("button", { name: /Stop looking at this run|इसे देखना बंद/ }));
      await page.keyboard.press("Enter");
      await thinkRow.focus();
      await page.keyboard.press("Enter");
      const settingsTab = page.getByRole("tab", { name: /^Settings$|^सेटिंग/ });
      if (await settingsTab.isVisible()) {
        await settingsTab.focus();
        await page.keyboard.press("Enter");
      }
      await tabTo(page, prompt);
      await page.keyboard.press("ControlOrMeta+a");
      await page.keyboard.type("Write a two line thank-you note for a customer called Meera. Keep it warm.");
      await page.keyboard.press("Escape");
      await page.keyboard.press("Escape");
      await expect(page.getByRole("button", { name: /^Make it live$|^चालू करें$/ })).toBeVisible();
      await tabTo(page, page.getByRole("button", { name: /^More$|^और$/ }).last());
      await page.keyboard.press("Enter");
      await page.getByRole("menuitem", { name: /^Versions$|संस्करण/ }).focus();
      await page.keyboard.press("Enter");
      const versions = page.getByRole("list", { name: /^Versions$|संस्करण/ });
      await expect(versions.getByRole("listitem")).toHaveCount(2);
      await shoot(page, "09-versions", look);
      // Its menu shows when the row has the focus.
      await tabTo(page, versions.getByRole("button", { name: /^Version 2$|^संस्करण 2$/ }));
      await page.keyboard.press("Tab");
      await expect(versions.getByRole("button", { name: /More for version 2|संस्करण 2 के लिए/ })).toBeFocused();
      await page.keyboard.press("Enter");
      await page.getByRole("menuitem", { name: /Make this one live|चालू करें/ }).focus();
      await page.keyboard.press("Enter");
      await expect(versions.getByText(/^Live$|^चालू$/)).toHaveCount(1);
      await shoot(page, "10-version-live", look);
      await page.keyboard.press("Escape");

      // Undo a removal.
      await thinkRow.focus();
      await page.keyboard.press("Enter");
      await page.keyboard.press("Escape");
      await thinkRow.focus();
      await page.keyboard.press("Space");
      await page.keyboard.press("Delete");
      await expect(main.getByRole("button", { name: /Think it through|सोचकर/ })).toHaveCount(0);
      await shoot(page, "11-removed", look);
      await page.keyboard.press("ControlOrMeta+z");
      await expect(main.getByRole("button", { name: /Think it through|सोचकर/ }).first()).toBeVisible();
      await shoot(page, "12-undone", look);

      // A routine that runs it every morning: made, switched off and on again.
      await page.goto(app.url + "/routines");
      await shoot(page, "13-routines-empty", look);
      await tabTo(page, main.getByRole("button", { name: /New routine|नया नियमित काम/ }).first());
      await page.keyboard.press("Enter");
      const dialog = page.getByRole("dialog");
      await tabTo(page, dialog.getByRole("radio").first());
      // Radix moves the focus a moment after the key goes down, and checks it only while the key is held.
      await page.keyboard.down("ArrowRight");
      await page.waitForTimeout(80);
      await page.keyboard.up("ArrowRight");
      await tabTo(page, dialog.getByRole("combobox", { name: /^Workflow$|^वर्कफ़्लो$/ }));
      await page.keyboard.press("Enter");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("Enter");
      await shoot(page, "14-routine-new", look);
      await tabTo(page, dialog.getByRole("button", { name: /^Save$|^सहेजें$/ }));
      await page.keyboard.press("Enter");
      await expect(dialog).toHaveCount(0);
      const routine = main.getByRole("listitem").first();
      await tabTo(page, routine.getByRole("button").first());
      await page.keyboard.press("Enter");
      const panel = page.getByRole("complementary").last();
      await tabTo(page, page.getByRole("button", { name: /^Pause$|^रोकें$/ }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("button", { name: /^Resume$|^फिर शुरू करें$/ })).toBeVisible();
      await shoot(page, "15-routine-paused", look);
      await tabTo(page, page.getByRole("button", { name: /^Resume$|^फिर शुरू करें$/ }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("button", { name: /^Pause$|^रोकें$/ })).toBeVisible();
      void panel;

      // Its look first fails: it says so, and says it again next time.
      const all = (await app.call("routines.list", {}, ws)) as { id: string }[];
      const r = (await app.call("routines.get", { id: all[0]!.id }, ws)) as Record<string, unknown>;
      // It looks at another workflow first, which is then removed.
      const start = {
        id: "start",
        kind: "trigger",
        title: "",
        config: { on: "manual" },
        position: { x: 0, y: 0 },
      };
      const other = (await app.call(
        "workflows.save",
        { title: "Price list", definition: { nodes: [start], edges: [] } },
        ws,
      )) as { id: string };
      await app.call(
        "routines.save",
        {
          id: r.id,
          title: r.title,
          schedule: r.schedule,
          do: r.do,
          check: { op: "workflows.get", input: { id: other.id }, only_if: "not_empty" },
        },
        ws,
      );
      await app.call("workflows.archive", { id: other.id }, ws);
      await app.call("workflows.remove", { id: other.id }, ws);
      await tabTo(page, page.getByRole("button", { name: /Do it now|अभी करें/ }));
      await page.keyboard.press("Enter");
      await expect(
        page
          .getByText(/Looking first did not work|पहले देखना/)
          .locator("visible=true")
          .first(),
      ).toBeVisible({ timeout: 15_000 });
      await shoot(page, "16-check-failed", look);

      // Work an agent had a hand in. Only an agent at work can write it, so the rows say so directly,
      // in the shape the engine writes them. One agent calls itself "You": it is still named an agent.
      const asha = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
      const you = (await app.call("agents.create", { name: "You" }, ws)) as { id: string };
      const theirs = (await app.call(
        "workflows.save",
        { title: "Follow up on quotes", definition: { nodes: [start], edges: [] } },
        ws,
      )) as { id: string };
      const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
      db.exec("PRAGMA busy_timeout = 4000");
      const hand = (who: string, part: string) => ({ who: `agent:${who}`, part, autonomy: "prepare" });
      db.prepare("UPDATE workflow_versions SET hands=? WHERE workflow_id=?").run(
        JSON.stringify([hand(asha.id, "wrote"), hand(you.id, "wrote")]),
        theirs.id,
      );
      db.prepare("UPDATE routines SET hands=?, state='paused', next_at=NULL WHERE workspace_id=?").run(
        JSON.stringify([hand(you.id, "wrote")]),
        ws,
      );
      db.close();
      await page.goto(`${app.url}/workflows/${theirs.id}`);
      await expect(
        page.getByText(/Changed by Asha and one other agent|बदला: Asha और एक और एजेंट/),
      ).toBeVisible();
      await shoot(page, "17-agent-wrote", look);
      await tabTo(page, page.getByRole("button", { name: /^More$|^और$/ }).last());
      await page.keyboard.press("Enter");
      await page.getByRole("menuitem", { name: /^Versions$|संस्करण/ }).focus();
      await page.keyboard.press("Enter");
      await expect(
        page.getByRole("list", { name: /^Versions$|संस्करण/ }).getByText(/Changed by|बदला/),
      ).toBeVisible();
      await shoot(page, "18-agent-versions", look);
      await page.goto(`${app.url}/routines`);
      await tabTo(page, main.getByRole("listitem").first().getByRole("button").first());
      await page.keyboard.press("Enter");
      await expect(page.getByText(/Switching it on makes it yours|चालू करने पर/)).toBeVisible();
      await shoot(page, "19-routine-agent", look);
    });

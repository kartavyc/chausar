/**
 * Photographs the way from "I want to earn more" to a running plan, screen by screen, with an invented
 * recruiter and a scripted AI (`tests/e2e/earning.ts`): 1440 and 390 wide, light in English and dark in
 * Hindi. Writes what axe finds and any words past an edge into axe.txt. Look at every picture.
 *
 *   npm run build && OUT=../docs/verification/plans \
 *     npx playwright test -c tests/look/playwright.config.ts plans.spec.ts --workers=1
 */
import { appendFileSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { type Page, expect, test } from "@playwright/test";
import { KEYS, StandInAi } from "../e2e/ai";
import { plan as planOf, research, turns, words } from "../e2e/earning";
import { inWords, pastTheEdge, story } from "../e2e/earning-story";
import { type World, startEngine } from "../e2e/engine";

const out = process.env.OUT ?? new URL("../../test-results/plans", import.meta.url).pathname;
const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const PORT = Number(process.env.CHAUSAR_E2E_PORT ?? 4810) + 50;
let world: World;
let ai: StandInAi;

test.describe.configure({ mode: "serial" });
test.beforeAll(async () => {
  mkdirSync(out, { recursive: true });
  world = await startEngine(PORT, { ui });
  ai = new StandInAi(PORT + 1);
  await ai.start();
  await world.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good });
});
test.afterAll(async () => {
  await ai?.stop();
  world?.stop();
});

for (const [language, colorScheme] of [
  ["en", "light"],
  ["hi", "dark"],
] as const)
  for (const [width, height] of [
    [1440, 900],
    [390, 844],
  ] as const)
    test(`finding your work ${language} ${colorScheme} ${width}`, async ({ browser }) => {
      test.setTimeout(240_000);
      const pages = await research(PORT + 2);
      ai.turns = turns(language, pages.url);
      const t = await inWords(language);
      const make = async (name: string) =>
        ((await world.call("workspaces.create", { name, kind: "business" })) as { id: string }).id;
      const ws = await make(language === "en" ? "Meera" : "मीरा");
      const context = await browser.newContext({
        timezoneId: "Asia/Kolkata",
        locale: "en-IN",
        colorScheme,
        reducedMotion: "reduce",
        viewport: { width, height },
      });
      const choose = (id: string) =>
        context.addInitScript(
          ([host, id, l]) => {
            localStorage.setItem("chausar.workspace", JSON.stringify({ [host!]: id }));
            const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
            localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
          },
          [new URL(world.url).host, id, language] as const,
        );
      const page = await context.newPage();
      const shoot = async (name: string, on: Page = page) => {
        await on.waitForTimeout(500);
        const file = `${name}-${width}-${colorScheme}-${language}`;
        await on.screenshot({ path: join(out, `${file}.png`) });
        const { violations } = await new AxeBuilder({ page: on })
          .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
          .analyze();
        const found = violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`);
        found.push(...(await pastTheEdge(on)).map((x) => `past the edge: ${x}`));
        appendFileSync(join(out, "axe.txt"), `${file}: ${found.length} findings\n`);
        for (const f of found) appendFileSync(join(out, "axe.txt"), `  ${f}\n`);
        expect.soft(found, file).toEqual([]);
      };
      /** The end of a long window as well, where the rest of it stands. */
      const end = async (name: string) => {
        const dialog = page.getByRole("dialog");
        await dialog.getByRole("heading").last().scrollIntoViewIfNeeded();
        await dialog.locator("article, li").last().scrollIntoViewIfNeeded();
        await shoot(name);
      };
      try {
        // Before anything is there.
        await choose(await make("Empty"));
        await page.goto(`${world.url}/#token=${world.token}`);
        await expect(page.locator("main").first()).toBeVisible();
        await page.goto(`${world.url}/plans`);
        await shoot("plans-empty");

        await choose(ws);
        await page.goto(world.url);
        const plan = await story(page, world, { ws, language }, async (name) => {
          await shoot(name);
          if (name === "switch-on") await end("switch-on-end");
        });

        // It runs, and what Chausar wants to change in it waits for her.
        const there = (await world.call("plans.get", { id: plan }, ws)) as { conversation_id: string };
        const text = words[language].less;
        await world.call("messages.send", { conversation_id: there.conversation_id, text }, ws);
        await page.goto(`${world.url}/plans/${plan}`);
        await expect(page.getByRole("button", { name: t("Change the plan"), exact: true })).toBeVisible({
          timeout: 20_000,
        });
        await page.getByRole("button", { name: t("Change the plan"), exact: true }).scrollIntoViewIfNeeded();
        await shoot("plan-change");

        // Paused, and what goes on is read before it does.
        await world.call("plans.pause", { id: plan }, ws);
        await page.goto(`${world.url}/plans/${plan}`);
        await page.getByRole("button", { name: t("See what goes on") }).click();
        await expect(page.getByRole("button", { name: t("Go on"), exact: true })).toBeEnabled();
        await shoot("goes-on");
        await page.goto(`${world.url}/plans?panel=ways:all`);
        await expect(page.getByText(t("You chose this")).first()).toBeVisible();
        await shoot("ways-all");

        // Somebody else's plan, resting on a playbook that still has to know a few things.
        const other = await make(language === "en" ? "Priya" : "प्रिया");
        const { plan: second } = (await world.call(
          "plans.save",
          {
            changes: {
              ...planOf(language),
              title: language === "en" ? "Overdue invoices for small firms" : "छोटी फ़र्मों के बकाया बिल",
              playbook: "overdue-payment-follow-up",
              answers: {
                business_name: "Priya Desk",
                owner_name: "Priya",
                city: "Pune",
                monthly_fee: "a lot",
              },
            },
            why: "A playbook",
          },
          other,
        )) as { plan: { id: string } };
        await choose(other);
        await page.goto(`${world.url}/plans/${second.id}`);
        await page.getByRole("button", { name: t("See what it would create") }).click();
        await expect(page.getByRole("button", { name: t("Connect a mailbox") })).toBeVisible();
        await shoot("playbook-asks");
      } finally {
        await context.close();
        await pages.stop();
      }
    });

/**
 * Photographs the job-search screens on a believable week of invented people, at 1440 and 390 wide,
 * light in English and dark in Hindi, and prints what axe finds. The week is grown through the
 * engine's own operations on a clock that moves forward a day at a time (`careers.seed.ts`); a second
 * engine holds a move from an invented old service. Look at every picture.
 *
 *   npm run build && OUT=../docs/verification/switchkar/screens \
 *     npx playwright test -c tests/look/playwright.config.ts careers.spec.ts
 */
import { appendFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { type Page, expect, test } from "@playwright/test";
import { KEYS, StandInAi } from "../e2e/ai";
import { type World, startEngine } from "../e2e/engine";
import { oldService } from "./careers-old.seed";
import { type StandInPhone, standInPhone } from "../e2e/phone-stand-in";
import { type Moving, type Week, growMove, growWeek, growWords, running } from "./careers.seed";

const out = process.env.OUT ?? new URL("../../test-results/careers", import.meta.url).pathname;
const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;
const PORT = Number(process.env.CHAUSAR_E2E_PORT ?? 4810) + 30;
const widths = [
  [1440, 900],
  [390, 844],
] as const;

test.describe.configure({ mode: "serial" });

let week: World;
let moving: World;
let ai: StandInAi;
let phone: StandInPhone;
let w: Week;
/** A workspace where the owner has written what people are told. */
let told: string;
let m: Moving;
const bare = mkdtempSync(join(tmpdir(), "chausar-bare-"));

test.beforeAll(async () => {
  test.setTimeout(600_000);
  mkdirSync(join(bare, "bin"), { recursive: true });
  mkdirSync(out, { recursive: true });
  const env: Record<string, string> = { HOME: bare, PATH: "/usr/bin:/bin" };
  week = await startEngine(PORT, { ui, env });
  phone = await standInPhone();
  ai = new StandInAi(PORT + 1);
  await ai.start();
  await week.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good });
  w = await growWeek(week, env);
  told = await growWords(week, phone);
  const env2: Record<string, string> = { HOME: bare, PATH: "/usr/bin:/bin" };
  moving = await startEngine(PORT + 2, { ui, env: env2 });
  await moving.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good });
  m = await growMove(moving, env2, oldService);
});

test.afterAll(async () => {
  await ai?.stop();
  await phone?.stop();
  for (const world of [week, moving]) {
    if (!world) continue;
    const home = world.home;
    world.stop();
    // A killed engine leaves the browser it opened; it is ours, found by its throwaway home.
    for (const pid of running(home)) process.kill(pid, "SIGKILL");
  }
  for (const f of m?.folders ?? []) rmSync(f, { recursive: true, force: true });
  rmSync(bare, { recursive: true, force: true });
});

for (const [language, colorScheme] of [
  ["en", "light"],
  ["hi", "dark"],
] as const)
  test(`job search ${language} ${colorScheme}`, async ({ browser }) => {
    test.setTimeout(600_000);
    const open = async (world: World, ws: string) => {
      const ctx = await browser.newContext({
        timezoneId: "Asia/Kolkata",
        locale: "en-IN",
        colorScheme,
        reducedMotion: "reduce",
      });
      await ctx.addInitScript(
        ([host, ws, l]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host!]: ws }));
          const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
          localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
        },
        [new URL(world.url).host, ws, language] as const,
      );
      const page = await ctx.newPage();
      await page.goto(`${world.url}/#token=${world.token}`);
      await expect(page.locator("main").first()).toBeVisible();
      return page;
    };
    const page = await open(week, w.ws);
    const shoot = async (on: Page, name: string, wide: number) => {
      await on.waitForTimeout(500);
      const file = `${name}-${wide}-${colorScheme}-${language}`;
      await on.screenshot({ path: join(out, `${file}.png`) });
      expect.soft(await on.evaluate(() => document.body.scrollWidth), file).toBeLessThanOrEqual(wide);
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
    const scene = async (
      name: string,
      path: string,
      act?: (on: Page) => Promise<void>,
      on = page,
      url = week.url,
    ) => {
      for (const [wide, high] of widths) {
        await on.setViewportSize({ width: wide, height: high });
        await on.goto(url + path);
        await expect(on.locator("main").first()).toBeVisible();
        await on.waitForTimeout(600);
        await act?.(on);
        await shoot(on, name, wide);
      }
    };
    const dialog = (on: Page) => on.getByRole("dialog");
    const p = w.people;

    await scene("today", "/careers");
    await scene("today-decide", "/careers", async (on) => {
      await on
        .getByRole("button", { name: /Decide|फ़ैसला करें/ })
        .first()
        .click();
    });
    await scene("people", "/careers/people");
    await scene("people-signups", "/careers/people?show=signups");
    await scene("people-add", "/careers/people", async (on) => {
      await on
        .getByRole("button", { name: /Add a person|व्यक्ति जोड़ें/ })
        .first()
        .click();
      await expect(dialog(on)).toBeVisible();
    });
    await scene("person-aarav", `/careers/people/${p.Aarav}`);
    await scene("person-vikram", `/careers/people/${p.Vikram}`, async (on) => {
      await on
        .getByRole("heading", { name: /Interviews|इंटरव्यू/ })
        .last()
        .scrollIntoViewIfNeeded();
    });
    await scene("person-erase", `/careers/people/${p.Karan}`, async (on) => {
      await on.getByRole("button", { name: /More for this person|इस व्यक्ति के लिए और/ }).click();
      await on.getByRole("menuitem", { name: /Erase|मिटाएँ/ }).click();
      await expect(dialog(on)).toBeVisible();
      await on.waitForTimeout(800);
    });
    await scene("application", `/careers?panel=job-application:${w.application}`);
    await scene("jobs", "/careers/jobs");
    const list = (await week.call("careers.shortlist", { candidate_id: p.Fatima }, w.ws)) as { id: string }[];
    if (list[0]) await scene("fit", `/careers/jobs?panel=job-fit:${list[0].id}`);
    const talks = (await week.call("careers.interviews", { candidate_id: p.Vikram }, w.ws)) as {
      id: string;
    }[];
    if (talks[0])
      await scene("interview", `/careers/people/${p.Vikram}?panel=job-interview:${p.Vikram}~${talks[0].id}`);
    await scene("interview-offered", `/careers/people/${p.Vikram}`, async (on) => {
      await on.getByRole("button", { name: /Times an employer offered|नियोक्ता के दिए समय/ }).click();
      await on.getByRole("form").first().scrollIntoViewIfNeeded();
    });
    await scene("profile-card", `/careers/people/${p.Neha}`, async (on) => {
      await on.getByRole("button", { name: /Show the card|कार्ड दिखाएँ/ }).click();
      await on.waitForTimeout(600);
      await on.getByRole("region", { name: /Their profile card|उनका प्रोफ़ाइल कार्ड/ }).scrollIntoViewIfNeeded();
    });
    await scene("shortlist-make", `/careers/people/${p.Neha}`, async (on) => {
      await on.getByRole("button", { name: /Make a shortlist|छोटी सूची बनाएँ/ }).click();
    });
    await scene("terms", "/careers/terms");
    await scene("terms-decide", "/careers/terms", async (on) => {
      await on
        .getByRole("button", { name: /^(Decide|फ़ैसला करें)$/ })
        .first()
        .click();
    });

    await scene("terms-refund", "/careers/terms", async (on) => {
      const row = on
        .getByRole("listitem")
        .filter({ hasText: /Refund|रिफ़ंड/ })
        .first();
      await row.getByRole("button", { name: /^(Decide|फ़ैसला करें)$/ }).click();
      await row.scrollIntoViewIfNeeded();
    });
    // What people are told, and somebody nobody knows.
    const words = await open(week, told);
    await scene("messages", "/careers/messages", undefined, words);
    for (const [name, title] of [
      ["messages-answers", /Approved answers|मंज़ूर जवाब/],
      ["messages-rules", /Rules for agents|एजेंटों के लिए नियम/],
    ] as const)
      await scene(
        name,
        "/careers/messages",
        (on) =>
          on.getByRole("heading", { name: title }).evaluate((el) => el.scrollIntoView({ block: "start" })),
        words,
      );
    await scene(
      "messages-write",
      "/careers/messages",
      async (on) => {
        await on
          .getByRole("button", { name: /^(Write it|इसे लिखें|लिखें|तैयार करें)$/ })
          .first()
          .click();
      },
      words,
    );
    await scene(
      "who-is-this",
      "/careers",
      async (on) => {
        await on
          .getByRole("button", { name: /^(Read it|पढ़ें)$/ })
          .first()
          .click();
      },
      words,
    );
    await words.context().close();

    // A workspace with nobody in it yet.
    const empty = (
      (await week.call("workspaces.create", { name: `Empty ${language}`, kind: "business" })) as {
        id: string;
      }
    ).id;
    const bare = await open(week, empty);
    await scene("empty-today", "/careers", undefined, bare);
    await scene("empty-jobs", "/careers/jobs", undefined, bare);
    await bare.context().close();

    // The move, in its own engine.
    const mv = await open(moving, m.ws);
    await mv.evaluate(
      ([ws, shadow, move]) =>
        localStorage.setItem("chausar.careers.moving", JSON.stringify({ [ws!]: { shadow, move } })),
      [m.ws, m.shadow, m.move] as const,
    );
    await scene("moving", "/careers/moving", undefined, mv, moving.url);
    await scene(
      "moving-step",
      "/careers/moving",
      async (on) => {
        await on.getByRole("heading", { name: /3\./ }).scrollIntoViewIfNeeded();
      },
      mv,
      moving.url,
    );
    await mv.context().close();
    await page.context().close();
  });

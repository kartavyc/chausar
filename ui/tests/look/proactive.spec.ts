/**
 * Photographs Home for a business that runs (the box, what needs the owner, what is worth doing
 * next, today, the month; the starters folded away), a flood of website enquiries and what they
 * were, a watched record that changed with before and after, the daily briefing settings and
 * Watching, at 1440 and 390 wide, light and dark, English and Hindi, and prints what axe finds.
 * Invented people, a throwaway engine, no AI asked for any of it.
 *
 *   OUT=/tmp/shots npx playwright test -c tests/look/playwright.config.ts proactive.spec.ts
 */
import { appendFileSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "../e2e/fixtures";
import { seedBusiness } from "./business.seed";

const out = process.env.OUT ?? new URL("../../test-results/proactive", import.meta.url).pathname;
const widths = [
  [1440, 900],
  [390, 844],
] as const;
type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
type Obj = { id: string };

/** Today in India, as the engine's workspaces are. */
const today = () => new Date(Date.now() + 5.5 * 3_600_000).toISOString().slice(0, 10);
const daysAgo = (n: number) =>
  new Date(Date.now() + 5.5 * 3_600_000 - n * 86_400_000).toISOString().slice(0, 10);

/** What a morning looks like: an appointment, a promise and an invoice due today, one long overdue. */
async function seedDay(call: Call, ws: string) {
  const c = (op: string, input: unknown = {}) => call(op, input, ws);
  const s = await seedBusiness(call, ws);
  const at = (h: number) => {
    const d = new Date(`${today()}T00:00:00+05:30`);
    return d.getTime() + h * 3_600_000;
  };
  await c("objects.create", {
    type: "appointment",
    fields: { title: "Root canal, second sitting", with: s.customers[1], starts_at: at(16) },
  });
  await c("objects.create", {
    type: "commitment",
    fields: { title: "Send the X-ray report", to: s.customers[6], due_on: today() },
  });
  const due = (await c("money.invoice_create", {
    customer: s.customers[7],
    due_days: 0,
    lines: [{ description: "Braces adjustment", qty: 1, unit_minor: 250_000 }],
  })) as Obj;
  await c("money.invoice_issue", { id: due.id });
  const late = (await c("money.invoice_create", {
    customer: s.customers[3],
    due_days: 7,
    lines: [{ description: "Crown, ceramic", qty: 1, unit_minor: 1_800_000 }],
  })) as Obj;
  await c("money.invoice_issue", { id: late.id, issue_date: daysAgo(40) });
  await c("insights.scan", {});
  return s;
}

/** A website whose form a stranger keeps filling: the sixth from one address in ten minutes is put aside. */
async function seedFlood(call: Call, ws: string, url: string) {
  const c = (op: string, input: unknown = {}) => call(op, input, ws);
  const reg = {
    number: "A52100000417",
    authority: "MahaRERA",
    website: "https://maharera.maharashtra.gov.in",
    checked_on: "2026-12-10",
  };
  const body = {
    business: {
      name: "Kaveri Dental Studio",
      phone: "+91 90000 12345",
      email: "desk@kaveri-dental.test",
      office: "FC Road, Pune",
      city: "Pune",
      state: "Maharashtra",
      agent_registration: reg,
    },
    languages: ["en"],
    design: { style: "plain", brand: "#1F5C4A" },
    home: ["hero", "contact"],
    listings: [],
    claims: [],
    form: { mode: "chausar", asks: [] },
    domain: "www.kaveri-dental.test",
  };
  const saved = (await c("sites.save", { title: "Kaveri Dental Studio", body })) as { site: { id: string } };
  const id = saved.site.id;
  await c("sites.texts_propose", {
    site_id: id,
    texts: [
      { key: "home.headline", lang: "en", text: "Gentle dental care on FC Road" },
      {
        key: "home.intro",
        lang: "en",
        text: "Check-ups, cleaning and braces, with the price told before we start.",
      },
    ],
  });
  await c("sites.texts_decide", { site_id: id, approve: true });
  await c("sites.form_address", { address: "https://enquiries.kaveri-dental.test" });
  await c("sites.build", { site_id: id });
  const key = ((await c("sites.get", { site_id: id })) as { site: { form_key: string } }).site.form_key;
  for (let i = 0; i < 6; i++)
    await fetch(`${url}/f/${key}`, {
      method: "POST",
      redirect: "manual",
      headers: { "content-type": "application/x-www-form-urlencoded" },
      body: `lang=en&name=Visitor+${i}&phone=%2B91+90000+5555${i}&consent=yes&message=Cheap+watches+for+you`,
    });
  return id;
}

/** A customer watched for changes, whose phone number then changed. */
async function seedWatched(call: Call, ws: string) {
  const c = (op: string, input: unknown = {}) => call(op, input, ws);
  const cu = (await c("objects.create", {
    type: "customer",
    fields: { name: "Nandini Kulkarni", phone: "+91 98220 11111", email: "nandini@example.test" },
  })) as Obj;
  const w = (await c("watches.save", { subject: "Nandini Kulkarni", kind: "record", target: cu.id })) as Obj;
  await c("watches.look", { id: w.id });
  await c("objects.update", { id: cu.id, fields: { phone: "+91 98220 22222" } });
  await c("watches.look", { id: w.id });
  await c("watches.save", {
    subject: "Prices at Smile Dental",
    kind: "page",
    url: "https://smile-dental.example/prices",
  });
  return cu.id;
}

for (const language of ["en", "hi"])
  for (const colorScheme of ["light", "dark"] as const)
    test(`proactive ${language} ${colorScheme}`, async ({ page, app }) => {
      const ws = await app.workspace("Kaveri Dental Studio");
      const empty = await app.workspace("Empty Shop");
      const watched = await app.workspace("Nandini's Tailoring");
      await seedDay(app.call, ws);
      await seedFlood(app.call, ws, app.url);
      await seedWatched(app.call, watched);
      await page.context().addInitScript((l) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
      }, language);
      await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
      await app.open(page, "/", ws);
      const other = await page.context().newPage();
      await app.open(other, "/", empty);
      const third = await page.context().newPage();
      await app.open(third, "/", watched);
      const shoot = async (on: Page, name: string, w: number) => {
        await on.waitForTimeout(500);
        const file = `${name}-${w}-${colorScheme}-${language}`;
        await on.screenshot({ path: join(out, `${file}.png`), fullPage: true });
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
      const scene = async (name: string, path: string, act?: (i: number) => Promise<void>, on = page) => {
        for (const [i, [w, h]] of widths.entries()) {
          await on.setViewportSize({ width: w, height: h });
          await on.goto(app.url + path);
          await on.waitForTimeout(600);
          await act?.(i);
          await shoot(on, name, w);
        }
      };

      // The heading counts what stands below it: two worth doing and the website's flood; where to
      // start in an empty workspace; one change to a watched customer.
      const heading = (p: Page) => p.getByRole("main").getByRole("heading", { level: 2 }).first();
      await scene("home", "/", async () => {
        await expect(heading(page)).toHaveText(language === "hi" ? "आज के लिए 3 काम" : "3 things for today");
      });
      await scene(
        "home-empty-day",
        "/",
        async () => {
          await expect(heading(other)).toHaveText(
            language === "hi" ? "किससे शुरू करें?" : "What should we start with?",
          );
        },
        other,
      );
      await scene("home-ideas", "/", async () => {
        await page.getByRole("button", { name: /Ideas to start with|शुरू करने के कुछ सुझाव/ }).click();
        await expect(
          page.getByRole("button", { name: /Other ways to begin|शुरू करने के और तरीके/ }),
        ).toBeVisible();
      });
      await scene("home-flood-enquiries", "/", async () => {
        await page
          .getByRole("button", { name: /Many enquiries came at once|एक साथ बहुत सी पूछताछ आईं/ })
          .click();
        await expect(page.getByRole("heading", { name: /One put aside|put aside|अलग रखी/ })).toBeVisible();
      });
      await scene(
        "home-watched-change",
        "/",
        async () => {
          await expect(heading(third)).toHaveText(
            language === "hi" ? "आज के लिए एक काम" : "One thing for today",
          );
        },
        third,
      );
      await scene("record-watch", "/", async () => {
        // The promise, opened from what its insight rests on, then watched from its own panel.
        await page
          .getByRole("button", { name: /What this rests on|यह किस पर टिका है/ })
          .nth(1)
          .click();
        await page.getByRole("dialog").getByRole("button").first().click();
        await page.getByRole("button", { name: /^(Watch|नज़र रखें)$/ }).click();
        await expect(page.getByRole("menuitem").first()).toBeVisible();
      });
      await scene("watching-list", "/settings/watching", undefined, third);
      await scene("home-rests-on", "/", async () => {
        await page
          .getByRole("button", { name: /What this rests on|यह किस पर टिका है/ })
          .first()
          .click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("home-figure-opens", "/", async () => {
        await page
          .getByRole("button", { name: /invoice due today|इनवॉइस आज देय/ })
          .first()
          .click();
        await expect(page.locator("aside[aria-label], [role=dialog]").first()).toBeVisible();
      });
      await scene("settings-briefing", "/settings/this-device", async () => {
        await page.getByRole("heading", { name: /Daily briefing|रोज़ की ब्रीफ़िंग/ }).scrollIntoViewIfNeeded();
      });
      await scene("watching-empty", "/settings/watching");
      await scene("watching-add", "/settings/watching", async () => {
        await page
          .getByRole("button", { name: /Watch something|किसी चीज़ पर नज़र रखें/ })
          .first()
          .click();
        await expect(page.getByRole("dialog")).toBeVisible();
      });
      await scene("watching-market-needs-search", "/settings/watching", async () => {
        await page
          .getByRole("button", { name: /Watch something|किसी चीज़ पर नज़र रखें/ })
          .first()
          .click();
        const d = page.getByRole("dialog");
        await d.getByRole("radio", { name: /A market|कोई बाज़ार/ }).click();
        await d.getByRole("textbox").first().fill("Dental clinics in Pune");
        await d.getByRole("textbox").nth(1).fill("dental clinic prices Pune");
        await page.getByRole("button", { name: /^(Watch|नज़र रखें)$/ }).click();
        await expect(d.locator("p.text-fail")).toBeVisible();
      });
    });

/** The briefing's figures and Watching, from the keyboard alone. */
test("proactive keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Kaveri Dental Studio");
  await seedDay(app.call, ws);
  await app.open(page, "/", ws);
  const reach = async (name: RegExp, tabs = 120) => {
    for (let i = 0; i < tabs; i++) {
      await page.keyboard.press("Tab");
      const hit = await page.evaluate(
        (src) =>
          new RegExp(src).test(
            (document.activeElement as HTMLInputElement | null)?.labels?.[0]?.textContent ||
              document.activeElement?.textContent ||
              document.activeElement?.getAttribute("aria-label") ||
              "",
          ),
        name.source,
      );
      if (hit) return;
    }
    throw new Error(`Could not reach ${name} from the keyboard`);
  };
  await expect(page.getByRole("button", { name: /invoice due today/ })).toBeVisible();
  // What is worth doing next comes before today's figures.
  await reach(/What this rests on/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await reach(/invoice due today/);
  await page.keyboard.press("Enter");
  await expect(page.locator("aside[aria-label], [role=dialog]").first()).toBeVisible();
  await page.keyboard.press("Escape");
  // The starters, folded away in a business that runs, open from the keyboard.
  await page.goto(app.url);
  await expect(page.getByRole("button", { name: /Ideas to start with/ })).toBeVisible();
  await reach(/Ideas to start with/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: /Other ways to begin/ })).toBeVisible();
  await page.goto(`${app.url}/settings/watching`);
  await expect(page.getByRole("button", { name: /Watch something/ })).toBeVisible();
  await reach(/Watch something/);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeVisible();
  await reach(/^Name/, 10);
  await page.keyboard.type("Sharma Dental");
  await page.keyboard.press("Tab");
  await page.keyboard.type("http://127.0.0.1:9/");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByText("Sharma Dental")).toBeVisible();
});

/** A watched record that changed: before and after on Home, and stopped from there, by keys alone. */
test("watching keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Nandini's Tailoring");
  await seedWatched(app.call, ws);
  await app.open(page, "/", ws);
  await expect(
    page.getByText(/\+91 98220 11111 → \+91 98220 22222|\+919822011111 → \+919822022222/),
  ).toBeVisible();
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press("Tab");
    if ((await page.evaluate(() => document.activeElement?.textContent ?? "")) === "Stop watching") break;
  }
  await page.keyboard.press("Enter");
  await expect(page.getByText("Nandini Kulkarni has changed")).toBeHidden();
  // Nothing waits, is late or due, or is set aside any more: only now does the heading say so.
  await expect(page.getByRole("main").getByRole("heading", { level: 2 }).first()).toHaveText(
    "Nothing needs you right now",
  );
  const left = (await app.call("watches.list", {}, ws)) as { kind: string }[];
  expect(left.map((w) => w.kind)).toEqual(["page"]);
});

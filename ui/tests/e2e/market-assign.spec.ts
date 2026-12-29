import type { Agent, Conversation, MarketDetail, MarketInstalled, RoutineRow } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function entry(app: Stage, ws: string, kind: string, id: string) {
  const d = (await app.call("market.get", { kind, id }, ws)) as MarketDetail;
  const path = "/market?panel=package:" + encodeURIComponent(kind + "/" + id + "@" + d.source.id);
  return {
    path,
    install: async () =>
      (await app.call("market.install", { kind, id, content: d.content }, ws)) as MarketInstalled,
  };
}

test("schedule the installed reporter on Fridays with its own prompt, then manage the existing routine", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Weekly reports");
  const { path } = await entry(app, ws, "agent", "weekly-reporter");
  const other = (await app.call("agents.create", { name: "Weekly reporter" }, ws)) as Agent;
  const routines = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Install", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Install Weekly reporter?" })
    .getByRole("button", { name: "Install", exact: true })
    .click();
  const done = page.getByRole("dialog", { name: "Weekly reporter is installed" });
  const begin = done.getByRole("button", { name: "Set a schedule" });
  await expect(begin).toBeVisible();
  await page.screenshot({ path: info.outputPath("assigned.png") });
  await begin.press("Enter");
  const editor = page.getByRole("dialog", { name: "New routine" });
  const task = editor.getByLabel("What to do");
  await expect(task).toHaveValue("Summarise this week’s sales and unpaid invoices.");
  await expect(editor.getByText("Who", { exact: true })).toHaveCount(0);
  expect(await routines()).toHaveLength(0);
  await task.fill("List overdue invoices every Friday.");
  await editor.getByLabel("Name", { exact: false }).fill("Invoice check");
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/panel=routine/);
  const made = ((await app.call("market.get", { kind: "agent", id: "weekly-reporter" }, ws)) as MarketDetail)
    .installed!;
  const installed = (await app.call(
    "market.installation",
    { installation: made.installation },
    ws,
  )) as MarketInstalled;
  const reporter = installed.items.find((i) => i.kind === "agent")!.id;
  expect(reporter).not.toBe(other.id);
  expect(await routines()).toMatchObject([
    {
      title: "Invoice check",
      schedule: { cron: "0 17 * * 5" },
      do: { agent_id: reporter, prompt: "List overdue invoices every Friday." },
      quiet: true,
      catch_up: "skip",
    },
  ]);
  await page.goto(app.url + path);
  const link = page.getByRole("button", { name: "Invoice check", exact: true });
  await expect(link).toBeVisible();
  await expect(page.getByRole("button", { name: "Set a schedule" })).toHaveCount(0);
  await link.click();
  await expect(page).toHaveURL(/panel=routine/);
  expect(await routines()).toHaveLength(1);
});

test("try a permitted skill in its own draft, without disturbing a new chat", async ({ app, page }, info) => {
  const ws = await app.workspace("Skill tryout");
  const { path, install } = await entry(app, ws, "skill", "payment-reminder");
  const skill = (await install()).items[0]!.id;
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  await app.call("agents.update", { id: lead.id, skills: ["@none"] }, ws);
  const allowed = (await app.call("agents.create", { name: "Arun", skills: [skill] }, ws)) as Agent;
  const messages: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      if (String(payload).includes("messages.send")) messages.push(String(payload));
    }),
  );
  await page.setViewportSize({ width: 390, height: 780 });
  await app.open(page, "/chat/new", ws);
  const other = page.locator("textarea").first();
  await other.fill("Continue organising the town fair");
  await page.goto(app.url + path);
  const ask = page.getByRole("button", { name: "Try in chat" });
  await expect(ask).toBeVisible();
  await page.screenshot({ path: info.outputPath("assignment-small.png") });
  await ask.press("Enter");
  const compose = page.getByRole("dialog", { name: /New chat with Arun/ });
  const text = compose.locator("textarea");
  await expect(text).toHaveValue("Draft a friendly reminder for an invoice due last week.");
  await text.fill("Draft a late payment note in French.");
  await page.screenshot({ path: info.outputPath("compose-small.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.keyboard.press("Escape");
  await expect(compose).toHaveCount(0);
  await page.reload();
  await page.getByRole("button", { name: "Resume task draft" }).click();
  await expect(text).toHaveValue("Draft a late payment note in French.");
  expect(messages).toHaveLength(0);
  await compose.getByRole("button", { name: "Send", exact: true }).click();
  await expect(page).toHaveURL(/\/chat\/[^/?]+$/);
  const chat = (await app.call(
    "conversations.get",
    { id: page.url().split("/").at(-1) },
    ws,
  )) as Conversation;
  expect(chat.agent_ids).toEqual([allowed.id]);
  expect(messages).toHaveLength(1);
  expect(messages[0]).toContain(skill);
  await page.goto(app.url + "/chat/new");
  await expect(other).toHaveValue("Continue organising the town fair");
});

test("another window scheduling this agent takes priority, even if paused", async ({ app, page }) => {
  const ws = await app.workspace("Collision");
  const { path, install } = await entry(app, ws, "agent", "sales-follow-up");
  const a = (await install()).items.find((i) => i.kind === "agent")!.id;
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Set a schedule" }).click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  await expect(editor).toBeVisible();
  await app.call(
    "routines.save",
    {
      title: "Already saved",
      do: { prompt: "Review leads", agent_id: a },
      schedule: { cron: "10 16 * * 1-5" },
      paused: true,
    },
    ws,
  );
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor.getByText(/already has a schedule/)).toBeVisible();
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("button", { name: "Already saved", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Set a schedule" })).toHaveCount(0);
  expect(await app.call("routines.list", {}, ws)).toMatchObject([{ state: "paused" }]);
});

test("another workspace cannot reuse this skill draft and revoked access never falls back to a different agent", async ({
  app,
  page,
  context,
}) => {
  const ws = await app.workspace("Original team");
  const { path, install } = await entry(app, ws, "skill", "weekly-summary");
  const skill = (await install()).items[0]!.id;
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Try in chat" }).click();
  await page.getByRole("dialog").locator("textarea").fill("Our project is called Willow");
  await app.call("agents.update", { id: lead.id, skills: ["@none"] }, ws);
  await expect(page.getByText(/No active agent has access/)).toBeVisible();
  await expect(page.getByRole("button", { name: "Try in chat" })).toHaveCount(0);
  await app.call("skills.switch", { id: skill, on: false }, ws);
  await page.getByRole("button", { name: "Open it", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "weekly-summary" })).toBeVisible();
  const ws2 = await app.workspace("Separate team");
  const second = await entry(app, ws2, "skill", "weekly-summary");
  await second.install();
  const other = await context.newPage();
  await app.open(other, second.path, ws2);
  await other.getByRole("button", { name: "Try in chat" }).click();
  await expect(other.getByRole("dialog").locator("textarea")).toHaveValue(
    "What changed this week and what needs attention?",
  );
});

test("finish a front desk installation by reviewing the required mailbox and returning to the installed agent", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Front desk setup");
  const { path } = await entry(app, ws, "agent", "front-desk");
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Install", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Install", exact: true }).click();
  const done = page.getByRole("dialog", { name: /is installed/ });
  await expect(done.getByRole("button", { name: "Try in chat" })).toHaveCount(0);
  await done.getByRole("button", { name: /Connect .+/ }).click();
  const review = page.getByRole("dialog", { name: "Email (IMAP and SMTP)" });
  await expect(review.getByRole("button", { name: "Set up a direct account" })).toBeVisible();
  await review.getByRole("button", { name: "Back to agent" }).click();
  await done.getByRole("button", { name: "Done", exact: true }).click();
  await expect(page).not.toHaveURL(/install=1/);
  await expect(done).toHaveCount(0);
});

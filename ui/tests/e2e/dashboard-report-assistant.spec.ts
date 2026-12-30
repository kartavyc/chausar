import type { Page } from "@playwright/test";
import type { Dashboard, MarketDetail, MarketInstalled, Run, Summary } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";

const desktop = "http://tauri.localhost";
const boardName = "Print workshop";
async function shop(app: Stage, page: Page) {
  const ws = await app.workspace("Kota printing");
  const call = (op: string, input: unknown = {}) => app.call(op, input, ws);
  const { to: day } = (await call("money.summary")) as Summary;
  const board = (await call("dashboards.save", {
    title: boardName,
    pages: [{ title: "Shop floor", widgets: [] }],
  })) as Dashboard;
  const read = () => call("dashboards.get", { id: board.id }) as Promise<Dashboard>;
  app.ai.asked = [];
  await desktopComputers(page, app, ws, []);
  await page.goto(desktop + "/dashboards");
  return { day, call, read, board };
}

async function chooseBoard(page: Page, hi = false) {
  const review = page.getByRole("button", { name: hi ? "रिपोर्ट जाँचें" : "Review report", exact: true });
  await expect(review).toBeVisible({ timeout: 15_000 });
  await review.click();
  await page.getByRole("menuitem", { name: boardName }).click();
  return page.getByRole("dialog", { name: hi ? "रिपोर्ट जोड़ें" : "Add report" });
}

test("an installed reporter reads money once and the owner edits, previews and saves after restart", async ({
  app,
  page,
  context,
}) => {
  test.setTimeout(60_000);
  const { call, day, read, board } = await shop(app, page);
  const ref = { kind: "agent", id: "weekly-reporter", source: "chausar" };
  const detail = (await call("market.get", ref)) as MarketDetail;
  const installed = (await call("market.install", { ...ref, content: detail.content })) as MarketInstalled;
  const agent = installed.items.find((i) => i.kind === "agent")!.id;
  await call("money.expense_record", {
    description: "Confidential ink rate",
    amount_minor: 245050,
    currency: "INR",
    spent_on: day,
  });
  const buyer = (await call("objects.create", { type: "customer", fields: { name: "Private buyer" } })) as {
    id: string;
  };
  const invoice = (await call("money.invoice_create", {
    customer: buyer.id,
    lines: [{ description: "Menus", unit_minor: 12345678 }],
  })) as { id: string };
  await call("money.invoice_issue", { id: invoice.id });
  const prompt = "Review the print workshop.";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "money.summary", input: {} } }),
      ([out]) => ({
        text: String(out).includes("245050")
          ? "Check the ink price. Unverified estimate ₹99,999."
          : "Missing tool data.",
      }),
    ],
  });
  const panel = page.getByRole("region", { name: "Reports and briefings" });
  await panel.getByRole("button", { name: "Business figures", exact: true }).click();
  await panel.getByLabel(/What should I look closer at/).fill(prompt);
  await panel.getByRole("button", { name: "Prepare with AI" }).click();
  const request = page.getByRole("dialog", { name: "Prepare with AI" });
  await expect(request.getByLabel("Request for your AI")).toHaveValue(/Review the print workshop/);
  await request.getByRole("combobox").click();
  await page.getByRole("option", { name: "Weekly reporter" }).click();
  expect(app.ai.asked).toEqual([]);
  expect(await call("runs.list")).toEqual([]);
  await request.getByRole("button", { name: "Ask in chat" }).click();
  await expect(page.getByRole("log")).toContainText("Check the ink price.", { timeout: 15_000 });
  await expect(page.getByRole("button", { name: "Review report", exact: true })).toBeVisible();
  const runs = (await call("runs.list")) as Run[];
  expect(runs).toMatchObject([{ kind: "ask", state: "done", agent_id: agent, tools: ["money.summary"] }]);
  const chat = page.url();
  const requests = app.ai.asked!.length;
  expect((await read()).version).toBe(board.version);
  await page.close();
  await app.kill();
  await app.restart();
  const reopened = await context.newPage();
  await reopened.goto(desktop + "/dashboards");
  await reopened.getByRole("button", { name: "Business figures", exact: true }).click();
  await reopened.getByRole("button", { name: "Reopen today’s report chat" }).click();
  await expect(reopened).toHaveURL(chat);
  const editor = await chooseBoard(reopened);
  const source = editor.getByLabel("Report source");
  await expect(source).toHaveValue(/Sales invoiced before tax · ₹1,23,456\.78 INR/);
  await expect(source).toHaveValue(/Expenses · ₹2,450\.50 INR/);
  await expect(source).not.toHaveValue(/Private buyer|Confidential|99,999|run_|obj_/);
  await editor.getByRole("checkbox", { name: /Still owed/ }).uncheck();
  await editor.getByText("Fill in the sections", { exact: true }).click();
  await editor.getByLabel("Which invoice to follow up and why").fill("Check the paper order first.");
  await editor.getByRole("button", { name: "Preview report" }).click();
  const body = editor.frameLocator("iframe").locator("body");
  await expect(body).toContainText("Check the paper order first.");
  await expect(body).not.toContainText("Still owed");
  expect((await read()).version).toBe(1);
  await editor.getByRole("button", { name: "Save report" }).click();
  const saved = reopened.getByRole("region", { name: "Report page" }).frameLocator("iframe").locator("body");
  await expect(saved).toContainText("₹1,23,456.78");
  await reopened.reload();
  await expect(saved).toContainText("Check the paper order first.");
  expect((await read()).version).toBe(2);
  expect(await call("tasks.list")).toEqual([]);
  expect(app.ai.asked).toHaveLength(requests);
});

for (const hi of [false, true]) {
  test(
    hi
      ? "narrow Hindi meeting report rejects a changed appointment"
      : "status report rejects a task changed after preview",
    async ({ app, page }) => {
      const { day, call, read } = await shop(app, page);
      const title = hi ? "कागज़ की जाँच" : "Check stock";
      const record = (await (hi
        ? call("objects.create", {
            type: "appointment",
            fields: { title, starts_at: Date.parse(day + "T10:30:00+05:30"), location: "Private location" },
          })
        : call("tasks.create", { title, brief: "Private notes" }))) as { id: string };
      if (hi) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.evaluate(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
        await page.reload();
      }
      const topic = hi ? "मुलाकात की तैयारी" : "Status update";
      app.ai.turns.push({
        when: topic,
        steps: [
          () => ({
            tool: hi
              ? { name: "objects.query", input: { type: "appointment" } }
              : { name: "tasks.list", input: {} },
          }),
          () => ({ text: hi ? "समय जाँचें।" : "Check the job." }),
        ],
      });
      await page.getByRole("button", { name: topic, exact: true }).click();
      await page
        .getByLabel(hi ? /किससे कब मिलना है/ : /Which project/)
        .fill(hi ? "जयपुर प्रिंट" : "Paper and ink");
      await page.getByRole("button", { name: hi ? "AI से तैयार कराएँ" : "Prepare with AI" }).click();
      const request = page.getByRole("dialog");
      expect(await request.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
      await request.getByRole("button", { name: hi ? "चैट में पूछें" : "Ask in chat" }).click();
      const editor = await chooseBoard(page, hi);
      const source = editor.getByLabel(hi ? "रिपोर्ट का मूल पाठ" : "Report source");
      await expect(source).toHaveValue(new RegExp(title));
      await expect(source).not.toHaveValue(/Private/);
      expect(await editor.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
      await editor.getByRole("button", { name: hi ? "रिपोर्ट का पूर्वावलोकन देखें" : "Preview report" }).click();
      const save = editor.getByRole("button", { name: hi ? "रिपोर्ट सहेजें" : "Save report" });
      await expect(save).toBeEnabled();
      if (hi) await call("objects.update", { id: record.id, fields: { location: "Different room" } });
      else await call("tasks.update", { id: record.id, event: "finish" });
      await save.click();
      await expect(editor).toContainText(hi ? "स्रोत बदल गए" : "report sources changed");
      await expect(source).toHaveValue(new RegExp(title));
      expect((await read()).version).toBe(1);
    },
  );
}

test("a reply without any evidence cannot become a report", async ({ app, page }) => {
  const { read } = await shop(app, page);
  app.ai.turns.push({
    when: "Deep research",
    steps: [
      () => ({ tool: { name: "objects.query", input: { type: "evidence" } } }),
      () => ({ text: "No sources. Estimated price ₹12,345." }),
    ],
  });
  await page.getByRole("button", { name: "Deep research", exact: true }).click();
  await page.getByLabel(/What decision are you making/).fill("Paper suppliers in Kota this quarter");
  await page.getByRole("button", { name: "Prepare with AI" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Ask in chat" }).click();
  const editor = await chooseBoard(page);
  await expect(page.getByRole("region", { name: "Report from chat" })).toContainText("no usable records");
  await expect(editor).toHaveCount(0);
  expect((await read()).version).toBe(1);
});

test("day plan uses the appointment, promise and open task the assistant read", async ({ app, page }) => {
  const { day, call, read } = await shop(app, page);
  const at = Date.parse(day + "T14:00:00+05:30");
  for (const [title, starts_at] of [
    ["Proof review", at],
    ["Tomorrow only", at + 86_400_000],
  ] as const)
    await call("objects.create", { type: "appointment", fields: { title, starts_at } });
  await call("objects.create", { type: "commitment", fields: { title: "Order paper", due_on: day } });
  await call("tasks.create", { title: "Count labels", due_at: at });
  app.ai.turns.push({
    when: "Plan my day",
    steps: [
      () => ({ tool: { name: "objects.query", input: { type: "appointment" } } }),
      () => ({ tool: { name: "objects.query", input: { type: "commitment" } } }),
      () => ({ tool: { name: "tasks.list", input: { open: true } } }),
      () => ({ text: "Check the order before the review." }),
    ],
  });
  await page.getByRole("button", { name: "Plan my day", exact: true }).click();
  await page.getByRole("button", { name: "Prepare with AI" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Ask in chat" }).click();
  const editor = await chooseBoard(page);
  const source = editor.getByLabel("Report source");
  for (const match of [/Proof review.*14:00/, /Order paper/, /Count labels/])
    await expect(source).toHaveValue(match);
  await expect(source).not.toHaveValue(/Tomorrow only|Check the order/);
  const boxes = await editor.getByRole("checkbox").all();
  expect(boxes).toHaveLength(3);
  for (const box of boxes) await box.uncheck();
  await expect(editor.getByRole("button", { name: "Preview report" })).toBeDisabled();
  expect((await read()).version).toBe(1);
});

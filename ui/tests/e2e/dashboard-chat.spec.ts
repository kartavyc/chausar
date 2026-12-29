import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { computers } from "./computers";
import { viewer } from "./dashboard-viewer";
import type { Dashboard, QueryResult, Snapshot, TypeDef } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";

const example = "Total leads and a chart by source";
const request = "Create a dashboard from this workspace’s records.\n\n" + example;
const change = "Count only referrals in the total. Keep the chart and note as they are.";
const title = "Workshop enquiries";
const chart = "Enquiries by source";
const note = "Check where each lead came from before following up.";
const bySource = {
  type: "lead",
  group_by: [{ field: "source" }],
  measures: [{ fn: "count", as: "leads" }],
};
const referrals = { type: "lead", where: [{ field: "source", op: "eq", value: "referral" }] };

function read<T>(value: unknown, op: string): T {
  const raw = String(value);
  const start = '<outside source="' + op + '">';
  if (!raw.startsWith(start) || !raw.endsWith("</outside>")) throw new Error(raw.slice(0, 300));
  return JSON.parse(raw.slice(start.length, -"</outside>".length)) as T;
}

function script(app: Stage) {
  app.ai.asked = [];
  app.ai.turns.push(
    {
      when: example,
      steps: [
        () => ({ tool: { name: "objects.type_get", input: { name: "lead" } } }),
        ([out]) => {
          const type = read<TypeDef>(out, "objects.type_get");
          const source = type.fields.find((f) => f.key === "source");
          if (!source) return { text: "No source field." };
          return {
            tool: {
              name: "objects.query",
              input: { ...bySource, type: type.name, group_by: [{ field: source.key }] },
            },
          };
        },
        ([, out]) => {
          const data = read<QueryResult>(out, "objects.query");
          if (!data.groups?.length) return { text: "No lead sources found." };
          return {
            tool: {
              name: "dashboards.save",
              input: {
                title,
                pages: [
                  {
                    title: "Enquiries",
                    widgets: [
                      { kind: "stat", title: "All leads", query: { type: "lead" } },
                      { kind: "bar", title: chart, query: bySource },
                      { kind: "text", title: "Follow up", options: { text: note } },
                    ],
                  },
                ],
              },
            },
          };
        },
        ([, , out]) => ({ text: "Saved " + read<Dashboard>(out, "dashboards.save").title + "." }),
      ],
    },
    {
      when: change,
      steps: [
        () => ({ tool: { name: "dashboards.list", input: {} } }),
        ([out]) => {
          const board = read<Dashboard[]>(out, "dashboards.list").find((d) => d.title === title);
          if (!board) return { text: "Dashboard missing." };
          return { tool: { name: "dashboards.get", input: { id: board.id } } };
        },
        ([, out]) => {
          const { id, version, title, pages } = read<Dashboard>(out, "dashboards.get");
          const total = pages[0]!.widgets![0]!;
          total.title = "Referral leads";
          total.query = referrals;
          return { tool: { name: "dashboards.save", input: { id, version, title, pages } } };
        },
        ([, , out]) => ({ text: "Saved version " + read<Dashboard>(out, "dashboards.save").version + "." }),
      ],
    },
  );
}

// Inspect the wire requests, including the prior turn that the agent saw on revision.
function verifyConversation(app: Stage, id: string) {
  type Item = { type: string; role?: string; content?: { text: string }[]; arguments?: string };
  const requests = app.ai.asked!.map((b) => b.input as Item[]);
  const turns = requests.filter((items) => items.at(-1)?.role === "user");
  const messages = turns.map((items) =>
    items.filter((i) => i.role === "user").map((i) => i.content?.[0]?.text),
  );
  expect(messages).toEqual([
    [expect.stringContaining(request)],
    [expect.stringContaining(request), expect.stringContaining(change)],
  ]);
  const calls = requests.flatMap((items) =>
    items.at(-1)?.type === "function_call_output" ? [JSON.parse(items.at(-2)!.arguments!)] : [],
  );
  expect(calls.map((c) => c.name)).toEqual([
    "objects.type_get",
    "objects.query",
    "dashboards.save",
    "dashboards.list",
    "dashboards.get",
    "dashboards.save",
  ]);
  expect(calls.at(-1).input).toMatchObject({ id, version: 1 });
}

// Only advance the two clocks of the real daily job in this stopped, disposable engine.
// The worker still has to claim the job, run the queries and write the snapshot itself.
function advanceDailyJob(home: string, ws: string, id: string) {
  const db = new DatabaseSync(home + "/chausar.sqlite");
  try {
    const now = Date.now();
    const job = db
      .prepare(
        `SELECT j.id, j.run_at FROM jobs j JOIN dashboards d
      ON d.workspace_id=j.workspace_id AND d.id=json_extract(j.payload,'$.id')
      WHERE d.id=? AND d.workspace_id=? AND d.schedule='daily' AND d.next_snapshot_at=j.run_at
      AND j.kind='dashboards.snapshot' AND j.state='queued'`,
      )
      .get(id, ws);
    expect(job?.run_at).toBeGreaterThan(now + 23 * 3600000);
    db.prepare("UPDATE dashboards SET next_snapshot_at=? WHERE id=? AND workspace_id=?").run(now, id, ws);
    db.prepare("UPDATE jobs SET run_at=? WHERE id=?").run(now, job!.id!);
  } finally {
    db.close();
  }
}

async function inspect(page: Page, names: string[]) {
  const stat = page.getByRole("region", { name: "Referral leads" });
  await expect(stat.getByText(String(names.length), { exact: true })).toBeVisible();
  await stat.getByRole("button", { name: "See source records" }).click();
  const records = page.getByRole("dialog", { name: "Referral leads" });
  await expect(records.getByRole("listitem")).toHaveCount(names.length);
  for (const name of names) await expect(records.getByText(name, { exact: true })).toBeVisible();
  await records.getByRole("button", { name: "Close" }).click();
  await expect(records).toHaveCount(0);
}

test("create a live dashboard in chat, revise its total and reconcile new leads", async ({
  fresh: app,
  second,
  page,
  context,
  browser,
}, info) => {
  test.setTimeout(60000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const { here: ws, there, host } = await computers(page, app, second, "viewer");
  await second.call("dashboards.from_template", { template: "money" }, there);
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  const desktop = "http://tauri.localhost/dashboards";
  const add = (name: string, source: string) =>
    app.call("objects.create", { type: "lead", fields: { name, source } }, ws);
  await add("Asha Vale", "referral");
  await add("Manu Park", "website");
  script(app);
  const reads: string[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "dashboards.data") reads.push(frame.input.id);
    }),
  );
  await page.goto(desktop);
  const ask = page.getByRole("form", { name: "Ask for a dashboard" });
  await ask.getByRole("button", { name: example }).click();
  await expect(ask.getByRole("textbox")).toBeFocused();
  await ask.getByRole("button", { name: "Open in new chat" }).click();
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await expect(box).toHaveValue(request);
  expect(await app.call("dashboards.list", {}, ws)).toEqual([]);
  expect(app.ai.asked).toEqual([]);
  await box.press("Enter");
  await expect(page.getByRole("log")).toContainText("Saved " + title + ".", { timeout: 12000 });
  const chat = page.url();
  const boards = async () => (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  const first = (await boards())[0]!;
  expect(first).toMatchObject({ version: 1, created_by: expect.stringMatching(/^agent:/) });
  const open = async () => {
    await page.getByRole("link", { name: "Dashboards", exact: true }).click();
    await page
      .getByRole("region", { name: "Saved dashboards" })
      .getByRole("link", { name: new RegExp(title) })
      .click();
  };
  await open();
  const card = (name: string) => page.getByRole("region", { name, exact: true });
  await expect(card("All leads").getByText("2", { exact: true })).toBeVisible();
  await expect(card("Follow up")).toContainText(note);
  await page.goto(chat);
  await box.fill(change);
  await box.press("Enter");
  await expect(page.getByRole("log")).toContainText("Saved version 2.", { timeout: 12000 });
  const id = first.id;
  verifyConversation(app, id);
  expect(await boards()).toMatchObject([{ id, version: 2 }]);
  const revised = (await app.call("dashboards.get", { id }, ws)) as Dashboard;
  const [total, bars, followUp] = first.pages[0]!.widgets!;
  expect(revised.pages[0]!.widgets).toEqual([
    { ...total, title: "Referral leads", query: referrals },
    bars,
    followUp,
  ]);
  expect(await app.call("dashboards.versions", { id }, ws)).toMatchObject([
    { version: 2, actor: first.created_by },
    { version: 1, actor: first.created_by },
  ]);
  await open();
  await expect(card("Referral leads").getByText("1", { exact: true })).toBeVisible();
  const saved = async () => (await app.call("dashboards.snapshots", { id }, ws)) as Snapshot[];
  await page.getByRole("button", { name: "Compare saved numbers" }).click();
  const dialog = page.getByRole("dialog", { name: "Saved numbers" });
  await dialog.getByRole("button", { name: "Save numbers now" }).click();
  await expect.poll(saved).toHaveLength(1);
  const daily = dialog.getByRole("radio", { name: "Every day" });
  await daily.click();
  await expect(daily).toBeChecked();
  await page.keyboard.press("Escape");
  await add("Bina Gale", "referral");
  await add("Dev Lake", "website");
  await expect(card("Referral leads").getByText("2", { exact: true })).toBeVisible();
  reads.length = 0;
  await page.getByRole("button", { name: "Refresh dashboard" }).click();
  await expect.poll(() => reads).toContain(id);
  await inspect(page, ["Asha Vale", "Bina Gale"]);
  // Both engines call their workspace Design room. Only the other one has Money overview.
  await page.keyboard.press("Control+Meta+2");
  await expect(page.getByRole("button", { name: /All computers/ })).toContainText(host);
  await page.getByRole("link", { name: "Dashboards", exact: true }).click();
  const remote = page.getByRole("region", { name: "Saved dashboards" });
  await expect(remote.getByRole("link")).toHaveCount(1);
  await expect(remote).toContainText("Money overview");
  await expect(page.getByRole("form", { name: "Ask for a dashboard" })).toHaveCount(0);
  expect(await second.call("conversations.list", {}, there)).toEqual([]);
  await page.close();
  // This lead has never been seen by an open dashboard or a manual refresh.
  await add("Ira Reed", "referral");
  await app.kill();
  advanceDailyJob(app.home, ws, id);
  await app.restart();
  await expect.poll(saved, { timeout: 12000 }).toMatchObject([
    { version: 2, data: { [total!.id!]: { total: 3 }, [bars!.id!]: { total: 5 } } },
    { version: 2, data: { [total!.id!]: { total: 1 }, [bars!.id!]: { total: 2 } } },
  ]);
  const reopened = await context.newPage();
  await reopened.goto(desktop);
  await reopened.getByRole("link", { name: /Workshop enquiries.*Daily snapshots/ }).click();
  await reopened.getByRole("button", { name: "Compare saved numbers" }).click();
  const history = reopened.getByRole("dialog", { name: "Saved numbers" });
  await expect(history.getByRole("radio", { name: "Every day" })).toBeChecked();
  const comparison = history
    .locator("section")
    .filter({ has: reopened.getByRole("heading", { name: "Referral leads" }) });
  await expect(comparison).toContainText(/Earlier\s*1\s*Later\s*3\s*Change in value\s*\+2/);
  await reopened.screenshot({ path: info.outputPath("daily.png") });
  await reopened.keyboard.press("Escape");
  const leads = (await app.call("objects.query", { type: "lead" }, ws)) as QueryResult;
  expect(leads.total).toBe(5);
  const names = leads.rows!.filter((r) => r.fields.source === "referral").map((r) => r.title);
  expect(names.sort()).toEqual(["Asha Vale", "Bina Gale", "Ira Reed"]);
  await inspect(reopened, names);
  await reopened
    .getByRole("region", { name: chart })
    .getByRole("button", { name: "See the numbers and records" })
    .click();
  const groups = reopened.getByRole("dialog", { name: chart });
  const rows = groups.getByRole("listitem");
  await expect(rows.filter({ hasText: /website/i })).toHaveText(/website\s*2/i);
  await expect(rows.filter({ hasText: /referral/i })).toHaveText(/referral\s*3/i);
  await groups.getByRole("button", { name: /referral/i }).click();
  await expect(groups.getByRole("listitem")).toHaveCount(names.length);
  for (const name of names) await expect(groups.getByText(name, { exact: true })).toBeVisible();
  await reopened.screenshot({ path: info.outputPath("referrals.png") });
  const paired = await browser.newPage();
  try {
    const call = await viewer(app, paired, [ws], "Workshop display");
    await paired.goto(app.url + "/dashboards");
    await paired.getByRole("link", { name: /Workshop enquiries/ }).click();
    await inspect(paired, names);
    await expect(
      paired.getByRole("button", { name: /Arrange|About Referral leads|Ask about this page/ }),
    ).toHaveCount(0);
    await expect(call("dashboards.save", { id, title, version: 2, pages: first.pages }, ws)).rejects.toThrow(
      /Your role on this Chausar does not allow/,
    );
    await expect(call("dashboards.schedule", { id, every: null }, ws)).rejects.toThrow(
      /Your role on this Chausar does not allow/,
    );
    await expect(call("dashboards.get", { id }, ws)).resolves.toMatchObject({
      version: 2,
      schedule: "daily",
    });
  } finally {
    await paired.close();
  }
});

test("a Hindi dashboard request leaves an existing chat draft intact until added", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("सितारा स्टूडियो");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]");
  const original = "मेरे पुराने नोट";
  await box.fill(original);
  await page.goto(app.url + "/dashboards");
  const form = page.getByRole("form", { name: "डैशबोर्ड माँगें" });
  const sample = "संभावित ग्राहकों की कुल संख्या और स्रोत के हिसाब से चार्ट";
  await form.scrollIntoViewIfNeeded();
  await expect(form.getByRole("group", { name: "अनुरोध के उदाहरण" }).getByRole("button")).toHaveCount(2);
  await page.screenshot({ path: info.outputPath("hindi.png") });
  await form.getByRole("button", { name: sample }).press("Enter");
  await form.getByRole("button", { name: "नई चैट में खोलें" }).press("Enter");
  await expect(page).toHaveURL(app.url + "/chat/new");
  await expect(box).toHaveValue(original);
  await page.getByRole("button", { name: "अपने मसौदे में जोड़ें" }).click();
  await expect(box).toHaveValue(original + "\n\nइस कार्यस्थान के रिकॉर्ड से एक डैशबोर्ड बनाएँ।\n\n" + sample);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

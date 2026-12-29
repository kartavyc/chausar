import { DatabaseSync } from "node:sqlite";
import type { Conversation, Dashboard, Message } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function reply(app: Stage, spec: unknown) {
  const ws = await app.workspace("Weekly review");
  const c = (await app.call("conversations.create", { title: "Interview activity" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: c.id, text: "Show this week by source" }, ws);
  const response = async () =>
    ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(response).toBeTruthy();
  const id = (await response())!.id;
  const checked = await app.call("view.check", { spec }, ws);
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx), -1)+1,NULL,? FROM message_parts WHERE message_id=?",
    ).run(id, JSON.stringify({ type: "view", spec: checked }), id);
  } finally {
    db.close();
  }
  return { ws, id, path: "/chat/" + c.id };
}

const review = {
  type: "stack",
  items: [
    { type: "text", size: "heading", text: "Interview pipeline" },
    {
      type: "chart",
      kind: "bar",
      x: "Day",
      series: [{ key: "n", label: "Bookings" }],
      data: [
        { Day: "Monday", n: 5, internal: "Private details" },
        { Day: "Tuesday", n: 7 },
        { Day: "Wednesday", n: 2 },
      ],
    },
    {
      type: "table",
      columns: [
        { key: "source", label: "Channel" },
        { key: "count", label: "Enquiries", numeric: true },
      ],
      rows: [
        { source: "Referrals", count: 8, internal: "Private details" },
        { source: "Events", count: 3 },
      ],
    },
  ],
};

test("pin a chart, revisit its source, avoid a duplicate and drop the figures when deleted", async ({
  app,
  page,
}, info) => {
  const { ws, path, id } = await reply(app, review);
  await app.open(page, path, ws);
  await page.setViewportSize({ width: 1280, height: 840 });
  const start = page.getByRole("button", { name: "Pin to dashboard" });
  await start.click();
  const editor = page.getByRole("dialog", { name: "Pin to dashboard" });
  await editor.getByLabel("Dashboard name").fill("Weekly report");
  await editor.getByLabel("Unit (optional)").fill("interviews");
  await editor.getByLabel("Title").fill("By day");
  await expect(editor.getByText(/Fixed figures/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("pin.png") });
  await editor.getByRole("button", { name: "Create and open" }).click();
  const card = page.getByRole("region", { name: "By day" });
  await expect(card.getByText("interviews", { exact: true })).toBeVisible();
  await expect(card.getByRole("figure", { name: "By day" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("saved.png") });
  const boards = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(boards).toHaveLength(1);
  expect(boards[0]!.published).toBe(false);
  const { html } = (await app.call("dashboards.publish_preview", { id: boards[0]!.id }, ws)) as {
    html: string;
  };
  expect(html).toContain("Monday");
  expect(html).not.toContain("Private details");
  expect(html).not.toContain("Referrals");
  expect(html).not.toContain(id);
  await card.getByRole("link", { name: "Original reply" }).click();
  await expect(page).toHaveURL(new RegExp(path + "\\?message=" + id));
  await start.click();
  await editor.getByRole("combobox", { name: "Destination" }).click();
  await page.getByRole("option", { name: "Weekly report" }).click();
  await expect(editor.getByText(/already on the page/)).toBeVisible();
  await editor.getByRole("button", { name: "Open dashboard" }).click();
  await expect(card.getByRole("link", { name: "Original reply" })).toBeVisible();
  await app.call("messages.remove", { id }, ws);
  await expect(card.getByText(/no longer available/)).toBeVisible();
  await expect(card.getByRole("figure")).toHaveCount(0);
});

test("pin a table to an existing page without overwriting newer changes", async ({ app, page }, info) => {
  const { ws, path } = await reply(app, review);
  const d = (await app.call(
    "dashboards.save",
    { title: "Friday review", pages: [{ title: "Totals" }, { title: "Sources" }] },
    ws,
  )) as Dashboard;
  await app.open(page, path, ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "Pin to dashboard" }).click();
  const editor = page.getByRole("dialog", { name: "Pin to dashboard" });
  await editor.getByRole("combobox", { name: "Chart or table" }).click();
  await page.getByRole("option", { name: /Channel/ }).click();
  await editor.getByRole("combobox", { name: "Destination" }).click();
  await page.getByRole("option", { name: "Friday review" }).click();
  await editor.getByRole("combobox", { name: "Page" }).click();
  await page.getByRole("option", { name: "Sources", exact: true }).click();
  await expect(editor.getByText("Referrals")).toBeVisible();
  await page.screenshot({ path: info.outputPath("phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await app.call(
    "dashboards.save",
    { id: d.id, version: d.version, title: "Updated review", pages: d.pages },
    ws,
  );
  const reload = editor.getByRole("button", { name: "Reload pages" });
  // A second writer invalidates the selected page. Never race a click against
  // that notification or ask Playwright to submit a known stale version.
  const pin = editor.getByRole("button", { name: "Pin and open" });
  await expect(reload).toBeVisible();
  await expect(pin).toBeDisabled();
  await reload.click();
  await expect(reload).toHaveCount(0);
  await editor.getByRole("combobox", { name: "Page" }).click();
  await page.getByRole("option", { name: "Sources", exact: true }).click();
  await editor.getByRole("button", { name: "Pin and open" }).click();
  await expect(page.getByRole("heading", { name: "Updated review" })).toBeVisible();
  await expect(page.getByText("Referrals")).toBeVisible();
  const saved = (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  expect(saved.version).toBe(3);
  expect(saved.pages[0]!.widgets).toHaveLength(0);
  expect(saved.pages[1]!.widgets?.[0]?.kind).toBe("table");
});

test("pin two text charts with identical titles beside a code example and discard the chat prose", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Monthly update");
  const c = (await app.call("conversations.create", { title: "Chart review" }, ws)) as Conversation;
  const prompt = "Compare booked work and this month's goal";
  const text = [
    "A private comment for the operator.",
    "",
    "````markdown",
    "```bar",
    "Source,Count",
    "Hidden,30",
    "```",
    "````",
    "",
    "```chart",
    "type: line",
    "title: Progress",
    "unit: calls",
    "Week,Bookings",
    '"March, west",9',
    "April,6",
    "```",
    "",
    "Here is the goal.",
    "~~~gauge",
    "title: Progress",
    "unit: sessions",
    "Done,Goal",
    "7,10",
    "~~~",
    "",
    "```bar",
    "Week,Count",
    "Missing close,18",
  ].join("\n");
  app.ai.turns.push({ when: prompt, steps: [() => ({ text })] });
  await app.open(page, "/chat/" + c.id, ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill(prompt);
  await box.press("Enter");
  const pin = page.getByRole("button", { name: "Pin to dashboard" });
  await expect(pin).toHaveCount(2, { timeout: 15000 });
  await pin.nth(1).click();
  const picker = page.getByRole("dialog", { name: "Pin to dashboard" });
  await expect(picker.getByLabel("Title")).toHaveValue("Progress");
  await expect(picker.getByLabel("Unit (optional)")).toHaveValue("sessions");
  await expect(picker.getByText("70.0%")).toBeVisible();
  await picker.getByLabel("Dashboard name").fill("Growth report");
  await page.screenshot({ path: info.outputPath("text-pin.png") });
  await picker.getByRole("button", { name: "Create and open" }).click();
  const goal = page.getByRole("region", { name: "Progress", exact: true });
  await expect(goal.getByText("70.0%")).toBeVisible();
  await goal.getByRole("button", { name: "View data" }).click();
  await expect(goal.getByRole("columnheader", { name: /Goal/ })).toBeVisible();
  await expect(goal.getByRole("cell", { name: "7", exact: true })).toBeVisible();
  const download = page.waitForEvent("download");
  await goal.getByRole("button", { name: "Download CSV" }).click();
  expect((await download).suggestedFilename()).toMatch(/\.csv$/);
  const [saved] = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(saved?.published).toBe(false);
  expect(JSON.stringify(saved)).not.toContain("Done");
  const { html } = (await app.call("dashboards.publish_preview", { id: saved!.id }, ws)) as { html: string };
  expect(html).toContain("Goal");
  expect(html).not.toMatch(/Bookings|March|Hidden|private comment|Missing close/);
  await goal.getByRole("link", { name: "Original reply" }).click();
  await pin.first().click();
  await expect(picker.getByLabel("Unit (optional)")).toHaveValue("calls");
  await picker.getByRole("combobox", { name: "Destination" }).click();
  await page.getByRole("option", { name: "Growth report" }).click();
  await picker.getByLabel("Title").fill("Bookings");
  await picker.getByRole("button", { name: "Pin and open" }).click();
  const bookings = page.getByRole("region", { name: "Bookings", exact: true });
  await expect(bookings.getByRole("figure")).toBeVisible();
  const table = bookings.getByRole("table", { name: "Bookings" });
  const march = table.getByRole("row").filter({ has: page.getByRole("rowheader", { name: "March, west" }) });
  await expect(march.getByRole("cell")).toHaveText("9");
  await expect(bookings.getByRole("group", { name: /Bookings/ })).toBeVisible();
  await page.screenshot({ path: info.outputPath("text-results.png") });
  const [updated] = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  expect(updated!.pages[0]!.widgets!.map((w) => w.kind)).toEqual(["table", "line"]);
  expect(updated!.pages[0]!.widgets!.map((w) => w.layout?.x)).toEqual([0, 6]);
  const response = ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).find(
    (m) => m.sender.kind === "agent",
  );
  await app.call("messages.remove", { id: response!.id }, ws);
  await expect(goal.getByText(/no longer available/)).toBeVisible();
  await expect(bookings.getByText(/no longer available/)).toBeVisible();
});

test("save only two selected rows and the visible client columns", async ({ app, page }, info) => {
  const table = {
    type: "table",
    columns: [
      { key: "channel", label: "Channel" },
      { key: "count", label: "Bookings", numeric: true },
      { key: "note", label: "Internal note" },
    ],
    rows: [
      { channel: "Direct", count: 5, note: "Private introduction" },
      { channel: "Referral", count: 3, note: "Do not share" },
      { channel: "Conference", count: 9, note: "Team note" },
    ],
  };
  const { ws, path, id } = await reply(app, {
    type: "stack",
    items: [{ type: "text", size: "heading", text: "Interview pipeline" }, table],
  });
  await app.open(page, path, ws);
  const row = (name: string) => page.getByRole("row").filter({ hasText: name });
  await row("Direct").getByRole("checkbox").click();
  await row("Conference").getByRole("checkbox").click();
  await page.getByRole("button", { name: "Pin selection" }).click();
  const picker = page.getByRole("dialog", { name: "Pin to dashboard" });
  await picker.getByRole("checkbox", { name: "Internal note" }).click();
  await expect(picker.getByText("2 of 3 rows in original order")).toBeVisible();
  await expect(picker.getByRole("table")).not.toContainText("Private introduction");
  await expect(picker.getByRole("table")).not.toContainText("Referral");
  await expect(picker.getByRole("table")).toContainText("Direct");
  await picker.getByLabel("Dashboard name").fill("Client report");
  await picker.getByLabel("Title", { exact: true }).fill("Selected sources");
  await page.screenshot({ path: info.outputPath("selected.png"), animations: "disabled" });
  await picker.getByRole("button", { name: "Create and open" }).click();
  const card = page.getByRole("region", { name: "Selected sources" });
  await expect(card).toContainText("Conference");
  await expect(card).not.toContainText("Internal note");
  const [board] = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  const ref = { id: board!.id };
  const result = await app.call("dashboards.data", ref, ws);
  const { html } = (await app.call("dashboards.publish_preview", ref, ws)) as { html: string };
  for (const value of [JSON.stringify(result), JSON.stringify(board), html]) {
    for (const hidden of ["Referral", "Private introduction", "Internal note", "Team note", "Do not share"])
      expect(value).not.toContain(hidden);
  }
  expect(html).toContain("Direct");
  expect(html).toContain("Conference");
  await app.call("messages.remove", { id }, ws);
  await expect(card.getByText(/no longer available/)).toBeVisible();
  await expect(card).not.toContainText("Conference");
});

test("a filtered chart beside chat pins the selected series and keeps the draft", async ({ app, page }) => {
  const chart = {
    type: "chart",
    kind: "bar",
    x: "period",
    series: [
      { key: "asked", label: "Enquiries" },
      { key: "confirmed", label: "Bookings" },
    ],
    data: [
      { period: "March", asked: 41, confirmed: 3 },
      { period: "April", asked: 58, confirmed: 7 },
    ],
  };
  const { ws, path } = await reply(app, {
    type: "stack",
    items: [
      { type: "text", size: "heading", text: "Outcomes" },
      { type: "row", items: [chart] },
    ],
  });
  await page.setViewportSize({ width: 1400, height: 920 });
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Keep beside chat" }).click();
  const side = page.getByRole("region", { name: "Reply beside chat" });
  await side.getByPlaceholder("Filter rows").fill("April");
  await side.getByRole("combobox", { name: "Visible series" }).click();
  await page.getByRole("option", { name: "Bookings", exact: true }).click();
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Discuss this month");
  await side.getByRole("button", { name: "Pin selection" }).click();
  const editor = page.getByRole("dialog", { name: "Pin to dashboard" });
  await expect(editor.getByRole("checkbox", { name: "Bookings" })).toBeChecked();
  await expect(editor.getByRole("checkbox", { name: "Enquiries" })).not.toBeChecked();
  await expect(editor.getByText("1 of 2 rows in original order")).toBeVisible();
  await editor.getByRole("button", { name: "Cancel" }).click();
  await expect(box).toHaveValue("Discuss this month");
  await expect(side.getByPlaceholder("Filter rows")).toHaveValue("April");
  await side.getByRole("button", { name: "Pin selection" }).click();
  await editor.getByLabel("Dashboard name").fill("April");
  await editor.getByRole("button", { name: "Create and open" }).click();
  await expect(page.getByRole("region", { name: "Selected data" })).toContainText("Bookings");
  const [board] = (await app.call("dashboards.list", {}, ws)) as Dashboard[];
  const result = (await app.call("dashboards.data", { id: board!.id }, ws)) as Record<
    string,
    { spec: typeof chart }
  >;
  const first = Object.values(result)[0]!.spec;
  expect(first.series).toEqual([chart.series[1]]);
  expect(first.data).toEqual([{ period: "April", confirmed: 7 }]);
});

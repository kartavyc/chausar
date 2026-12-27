import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import type { Conversation, Message } from "../../src/contracts";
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
  return { ws, path: "/chat/" + c.id };
}

test("filter a reply chart, keep a selection across expansion and add it to an unsent draft", async ({
  app,
  page,
}, info) => {
  const { ws, path } = await reply(app, {
    type: "stack",
    items: [
      { type: "text", text: "Interviews by source", size: "heading" },
      {
        type: "chart",
        kind: "bar",
        x: "Source",
        series: [
          { key: "a", label: "Booked" },
          { key: "b", label: "Completed" },
        ],
        data: [
          { Source: "Referrals", a: 9, b: 6, extra: "Internal notes" },
          { Source: "Web", a: 13, b: 5 },
          { Source: "Web partners", a: 4, b: 3 },
          { Source: "Community", a: 8, b: 7 },
        ],
      },
    ],
  });
  await app.open(page, path, ws);
  await page.setViewportSize({ width: 1280, height: 855 });
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Look closely at");
  await expect(page.getByRole("figure", { name: "Interviews by source" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("chart.png") });
  await page.getByRole("radio", { name: "Data", exact: true }).click();
  await page.getByPlaceholder("Filter rows").fill("Web");
  const table = page.getByRole("table", { name: "Interviews by source" });
  await expect(table.getByText("Referrals")).toHaveCount(0);
  await table.getByRole("button", { name: "Booked" }).click();
  const csv = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download CSV" }).click();
  expect(readFileSync(await (await csv).path(), "utf8").trim()).toBe(
    '"Source","Booked","Completed"\r\n"Web partners",4,3\r\n"Web",13,5',
  );
  await table.getByRole("row").filter({ hasText: "Web partners" }).getByRole("checkbox").click();
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  const dialog = page.getByRole("dialog", { name: "Interviews by source" });
  await expect(dialog.getByPlaceholder("Filter rows")).toHaveValue("Web");
  await expect(dialog.getByText("1 selected")).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("rows.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await dialog.getByRole("button", { name: "Quote rows in draft" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(box).toHaveValue(
    "Look closely at\n\n> Interviews by source\n> Source | Booked | Completed\n> Web partners | 4 | 3\n\n",
  );
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  await page.getByPlaceholder("Filter rows").fill("missing");
  await expect(page.getByText("No matching rows")).toBeVisible();
  await expect(page.getByRole("button", { name: "Quote rows in draft" })).toHaveCount(0);
});

test("table exports only visible columns and selected rows, with spreadsheet formulas neutralised", async ({
  app,
  page,
}) => {
  const { ws, path } = await reply(app, {
    type: "table",
    columns: [
      { key: "#", label: "@Lead" },
      { key: "cost", label: "Change", numeric: true },
    ],
    rows: [
      { "#": " =SUM(2,3)", cost: -5, extra: "Internal notes" },
      { "#": "Web", cost: 45 },
    ],
  });
  await app.open(page, path, ws);
  const table = page.getByRole("table", { name: "Table", exact: true });
  await table.getByRole("row").filter({ hasText: "=SUM" }).getByRole("checkbox").click();
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download selected CSV" }).click();
  expect(readFileSync(await (await download).path(), "utf8").trim()).toBe(
    `"'@Lead","Change"\r\n"' =SUM(2,3)",-5`,
  );
  await page.getByPlaceholder("Filter rows").fill("Web");
  await expect(page.getByRole("button", { name: "Download selected CSV" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Download CSV" })).toBeVisible();
});

test("change chart style and inspect one series without changing the answer or its export", async ({
  app,
  page,
}, info) => {
  const { ws, path } = await reply(app, {
    type: "chart",
    kind: "bar",
    x: "Week",
    series: [
      { key: "new", label: "Booked" },
      { key: "seen", label: "Attended" },
    ],
    data: [
      { Week: "April 1", new: 8, seen: 5 },
      { Week: "April 8", new: 0, seen: 0 },
      { Week: "April 15", new: 3, seen: 2 },
      { Week: "May 1", new: 10, seen: 9 },
    ],
  });
  await app.open(page, path, ws);
  const view = page.getByRole("combobox", { name: "Chart style" });
  await expect(view).toContainText("Bars");
  const sent: string[] = [];
  page.on("request", (req) => {
    if (req.url().includes("messages.send")) sent.push(req.url());
  });
  await page.getByPlaceholder("Filter rows").fill("April");
  await view.click();
  await page.getByRole("option", { name: "Line", exact: true }).click();
  await page.getByRole("combobox", { name: "Visible series" }).click();
  await page.getByRole("option", { name: "Attended", exact: true }).click();
  const figure = page.getByRole("figure");
  await expect(figure.locator("tbody tr")).toHaveCount(3);
  await expect(figure.locator("tbody td")).toHaveText(["5", "0", "2"]);
  await expect(figure.locator("svg circle")).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("style.png") });
  await page.getByRole("radio", { name: "Data", exact: true }).click();
  await page.getByRole("row").filter({ hasText: "April 15" }).getByRole("checkbox").click();
  await page.getByRole("radio", { name: "Chart", exact: true }).click();
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("combobox", { name: "Chart style" })).toContainText("Line");
  await expect(dialog.locator("tbody td")).toHaveText(["2"]);
  const csv = page.waitForEvent("download");
  await dialog.getByRole("button", { name: "Download selected CSV" }).click();
  expect(readFileSync(await (await csv).path(), "utf8").trim()).toBe(
    '"Week","Booked","Attended"\r\n"April 15",3,2',
  );
  await dialog.getByRole("button", { name: "Original chart" }).click();
  await expect(dialog.getByRole("combobox", { name: "Chart style" })).toContainText("Bars");
  await expect(dialog.locator("tbody td")).toHaveText(["3", "2"]);
  await expect(dialog.getByPlaceholder("Filter rows")).toHaveValue("April");
  expect(sent).toEqual([]);
});

test("line and area charts keep isolated measurements visible across gaps", async ({ app, page }) => {
  const { ws, path } = await reply(app, {
    type: "chart",
    kind: "bar",
    x: "Week",
    series: [{ key: "count", label: "Bookings" }],
    data: [
      { Week: "A", count: 5 },
      { Week: "B", count: null },
      { Week: "C", count: -2 },
      { Week: "D", count: null },
    ],
  });
  await app.open(page, path, ws);
  const figure = page.getByRole("figure", { name: "Bookings" });
  for (const style of ["Line", "Area chart"]) {
    await page.getByRole("combobox", { name: "Chart style" }).click();
    await page.getByRole("option", { name: style, exact: true }).click();
    await expect(figure.locator("svg circle")).toHaveCount(2);
    await expect(figure.locator("tbody td")).toHaveText([
      "5",
      "No value recorded",
      "-2",
      "No value recorded",
    ]);
  }
});

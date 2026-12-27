import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";
import type { Conversation, Message, Task } from "../../src/contracts";

test("expand an interactive reply, return with edits intact and submit it once", async ({ app, page }) => {
  const ws = await app.workspace("Planning table");
  const c = (await app.call("conversations.create", { title: "Daily plan" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: c.id, text: "Hello" }, ws);
  const answer = async () =>
    ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    )?.id;
  await expect.poll(answer).toBeTruthy();
  const id = await answer();
  const spec = await app.call(
    "view.check",
    {
      spec: {
        type: "form",
        fields: [{ name: "title", label: "Work item", kind: "text", required: true }],
        label: "Add task",
        submit: { op: "tasks.create", input: {} },
      },
    },
    ws,
  );
  // Insert the validated view just as view.show does on a running agent's message.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx), -1)+1,NULL,? FROM message_parts WHERE message_id=?",
    ).run(id!, JSON.stringify({ type: "view", spec }), id!);
  } finally {
    db.close();
  }
  await app.open(page, "/chat/" + c.id, ws);
  await page.getByLabel("Work item").fill("Check stock");
  await page.getByRole("button", { name: "Expand interactive reply" }).click();
  const d = page.getByRole("dialog", { name: "Interactive reply" });
  await expect(d.getByLabel("Work item")).toHaveValue("Check stock");
  await d.getByLabel("Work item").fill("Check new stock");
  await page.keyboard.press("Escape");
  await expect(page.getByLabel("Work item")).toHaveValue("Check new stock");
  expect(await app.call("tasks.list", {}, ws)).toEqual([]);
  await page.getByRole("button", { name: "Add task", exact: true }).click();
  await expect
    .poll(async () => ((await app.call("tasks.list", {}, ws)) as Task[]).map((t) => t.title))
    .toEqual(["Check new stock"]);
  const receipt = page.getByRole("status").filter({ hasText: "Check new stock" });
  await expect(receipt.getByRole("link", { name: "Check new stock" })).toBeVisible();
  await expect(page.getByLabel("Work item")).toBeDisabled();
  await receipt.getByRole("button", { name: "Start another" }).click();
  await page.getByLabel("Work item").fill("   ");
  await page.getByLabel("Work item").press("Enter");
  expect(((await app.call("tasks.list", {}, ws)) as Task[]).length).toBe(1);
  await page.getByLabel("Work item").fill("Check revised stock");
  await page.getByRole("button", { name: "Add task", exact: true }).dblclick();
  await expect.poll(async () => ((await app.call("tasks.list", {}, ws)) as Task[]).length).toBe(2);
});

test("inspect a spreadsheet and a page without remote loads, then quote selected words without sending", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Table studio");
  await app.open(page, "/chat/new", ws);
  const pending = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach files" }).click();
  const html =
    '<h1>Orders this week</h1><details><summary>More figures</summary><p>Check the Tuesday total</p></details><script>document.body.remove()</script><img src="https://illustration.invalid/test"><form><input name="secret"></form>';
  const outside: string[] = [];
  await page.route("https://illustration.invalid/**", async (r) => {
    outside.push(r.request().url());
    await r.abort();
  });
  await (
    await pending
  ).setFiles([
    { name: "small.csv", mimeType: "text/csv", buffer: Buffer.from("Type,Total\nIn person,48\nWeb,12\n") },
    { name: "review.html", mimeType: "text/html", buffer: Buffer.from(html) },
  ]);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Review these files");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  await page.getByRole("button", { name: "Explore table" }).click();
  const table = page.getByRole("dialog", { name: "small.csv" });
  await expect(table.getByText("In person")).toBeVisible();
  await table.getByLabel("Filter rows").fill("Web");
  await expect(table.getByText("Web", { exact: true })).toBeVisible();
  await expect(table.getByText("In person")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await box.fill("First draft");
  await page.getByRole("button", { name: "Read page" }).click();
  const d = page.getByRole("dialog", { name: "review.html" });
  await d.getByText("More figures").click();
  await expect(d.locator("script, img, input, form")).toHaveCount(0);
  const sentence = d.getByText("Check the Tuesday total", { exact: true });
  await sentence.click({ clickCount: 3 });
  await page.screenshot({ path: info.outputPath("inspect.png") });
  await d.getByRole("button", { name: "Quote in draft" }).click();
  await expect(box).toHaveValue("First draft\n\n> Check the Tuesday total\n\n");
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  expect(outside).toEqual([]);
});

test("generated actions show real search results and review hidden task inputs under the engine’s own name", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Action studio");
  const c = (await app.call("conversations.create", { title: "Daily work" }, ws)) as Conversation;
  await app.call(
    "tasks.create",
    { title: "Review open orders", brief: "Do not display customer context" },
    ws,
  );
  await app.call("messages.send", { conversation_id: c.id, text: "Hello" }, ws);
  const message = async () =>
    ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(message).toBeTruthy();
  const id = (await message())!.id;
  const spec = await app.call(
    "view.check",
    {
      spec: {
        type: "stack",
        items: [
          { type: "text", size: "heading", text: "Today’s work" },
          { type: "button", label: "Check open tasks", press: { op: "tasks.list", input: {} } },
          {
            type: "button",
            label: "Inspect stock",
            press: { op: "tasks.create", input: { title: "Reorder tea" } },
          },
          {
            type: "form",
            label: "Schedule work",
            submit: { op: "tasks.create", input: { title: "Confirm details" } },
            fields: [{ name: "priority", kind: "number", required: true, label: "Urgency" }],
          },
        ],
      },
    },
    ws,
  );
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx), -1)+1,NULL,? FROM message_parts WHERE message_id=?",
    ).run(id, JSON.stringify({ type: "view", spec }), id);
  } finally {
    db.close();
  }
  await app.open(page, "/chat/" + c.id, ws);
  await page.getByRole("button", { name: "Check open tasks", exact: true }).click();
  const receipt = page.getByRole("status").filter({ hasText: "Review open orders" });
  await expect(receipt.getByRole("link", { name: "Review open orders" })).toBeVisible();
  await expect(receipt).not.toContainText("Do not display");
  await page.getByLabel("Urgency").fill("1e9999");
  await page.getByLabel("Urgency").press("Enter");
  await expect(page.getByText("Enter a valid number for Urgency.")).toBeVisible();
  await page.getByLabel("Urgency").fill("3");
  await expect(page.getByText("Enter a valid number for Urgency.")).toHaveCount(0);
  await page.getByRole("button", { name: "Inspect stock", exact: true }).click();
  const ask = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(ask.getByRole("heading", { name: "Create a task" })).toBeVisible();
  await expect(ask).toContainText("Reorder tea");
  await page.screenshot({ path: info.outputPath("review-action.png") });
  await page.keyboard.press("Escape");
  expect(((await app.call("tasks.list", {}, ws)) as Task[]).length).toBe(1);
  await page.getByRole("button", { name: "Inspect stock", exact: true }).click();
  await ask.getByRole("button", { name: "Create a task", exact: true }).click();
  await expect(page.getByRole("link", { name: "Reorder tea" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("action-results.png") });
  await page.getByRole("link", { name: "Reorder tea" }).click();
  await expect(page).toHaveURL(/work\?panel=task/);
  await expect(page.getByRole("heading", { name: "Reorder tea" }).first()).toBeVisible();
});

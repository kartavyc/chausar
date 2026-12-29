import { readFile, readdir } from "node:fs/promises";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";

test("a restored business never claims that queued work is running", async ({ page, app }, info) => {
  const ws = await app.workspace("Peepal Studio");
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  db.exec("PRAGMA busy_timeout = 5000");
  db.prepare("INSERT INTO holds(workspace_id, why, since) VALUES(?, ?, ?)").run(ws, "put_back", Date.now());
  db.close();
  const { id } = (await app.call("conversations.create", { title: "Studio schedule" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Check the schedule" }, ws);
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const list = page.getByRole("complementary", { name: "Conversations" });
  await expect(list.getByText("Business asleep")).toBeVisible();
  await expect(list.getByText("Working", { exact: true })).toHaveCount(0);
  await expect(page.getByText(/starts when this business is switched on/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("held.png") });
  await page.getByRole("button", { name: "See progress and steps" }).click();
  await expect(page.getByText("How this was made").first()).toBeVisible();
  await page.goto(app.url + "/");
  await expect(page.getByText("Unfinished work", { exact: true })).toBeVisible();
  await expect(page.getByText("Business asleep", { exact: true })).toBeVisible();
  await expect(page.getByText("Working now", { exact: true })).toHaveCount(0);
});

test("editing survives a reload, keeps the message back until Save, then delivers it once", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Willow Studio");
  const { id } = (await app.call("conversations.create", { title: "Poster copy" }, ws)) as { id: string };
  await app.call("conversations.pause", { id }, ws);
  const input = { conversation_id: id };
  await app.call("messages.send", { ...input, text: "First draft" }, ws);
  await app.open(page, "/chat/" + id, ws);
  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(queue.getByRole("button", { name: /Stop the current work/ })).toHaveCount(0);
  await queue.getByRole("button", { name: "Change" }).click();
  await queue.getByRole("textbox").fill("Second draft");
  await page.reload();
  await expect(queue.getByText("Waiting for edits")).toBeVisible();
  await page.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(page.getByRole("button", { name: "Resume", exact: true })).toHaveCount(0);
  await expect(queue.getByText("First draft")).toBeVisible();
  await queue.getByRole("button", { name: "Continue editing" }).click();
  await expect(queue.getByRole("textbox")).toHaveValue("Second draft");
  await page.screenshot({ path: info.outputPath("edit.png") });
  await queue.getByRole("button", { name: "Save" }).click();
  await expect(queue).toHaveCount(0);
  const mine = page.getByRole("article", { name: "You said" });
  await expect(mine).toHaveCount(1);
  await expect(mine).toContainText("Second draft");
  await expect(mine).not.toContainText("First draft");
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(/openai/i);
  await expect.poll(() => app.call("messages.queue", input, ws)).toEqual([]);
});

test("the owner can find an archived conversation and save its messages in order", async ({ page, app }) => {
  const ws = await app.workspace("Little Repairs");
  const { id } = (await app.call("conversations.create", { title: "Repair estimates" }, ws)) as {
    id: string;
  };
  await app.call("messages.send", { conversation_id: id, text: "Estimate two tables" }, ws);
  await app.open(page, "/chat/" + id, ws);
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(/openai/i);
  await app.call("conversations.archive", { id }, ws);
  await page.goto(app.url + "/chat");
  await page.getByRole("button", { name: "Filter conversations" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Archived" }).click();
  await page.getByRole("link", { name: "Repair estimates" }).click();
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await expect(page.getByRole("menuitem", { name: "Pause", exact: true })).toHaveCount(0);
  const download = page.waitForEvent("download");
  await page.getByRole("menuitem", { name: /Download conversation/ }).click();
  const file = await download;
  expect(file.suggestedFilename()).toBe("Repair estimates.md");
  const text = await readFile(await file.path(), "utf8");
  expect(text).toMatch(/# Repair estimates[\s\S]+Estimate two tables[\s\S]+openai/i);
  await page.getByRole("button", { name: "Open it again" }).click();
  await expect(page.getByRole("textbox", { name: /Message Chausar/ })).toBeVisible();
});

test("a failed attachment cannot silently turn into a text-only send", async ({ page, app }) => {
  const ws = await app.workspace("Palette Co");
  await app.open(page, "/chat/new", ws);
  await page.route("**/files?**", (route) => route.abort());
  const picker = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach files" }).click();
  await (
    await picker
  ).setFiles({ name: "order.txt", mimeType: "text/plain", buffer: Buffer.from("Two tables") });
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Total this order");
  await expect(page.getByText(/Remove the failed attachment/)).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue("Total this order");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toHaveAttribute(
    "aria-disabled",
    "true",
  );
  await page.getByRole("button", { name: "Remove order.txt" }).click();
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "You said" })).toContainText("Total this order");
});

test("Home and new-chat drafts stay with their own business", async ({ page, app }) => {
  const ws = await app.workspace("Orchid Club");
  await app.workspace("Rover Club");
  await app.open(page, "/", ws);
  const ask = page.getByRole("textbox", { name: /Ask Chausar/ });
  const newChat = page.getByRole("textbox", { name: /Message Chausar/ });
  const switchTo = async (name: string) => {
    await page.getByRole("button", { name: /Workspace: / }).click();
    await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
    await expect(page.getByRole("button", { name: "Workspace: " + name })).toBeVisible();
  };
  await ask.fill("Orchid's private business plan");
  await page.goto(app.url + "/chat/new");
  await newChat.fill("Orchid's private draft");
  await switchTo("Rover Club");
  await expect(ask).toHaveValue("");
  await ask.fill("Rover messages");
  await page.keyboard.press("ControlOrMeta+Shift+o");
  await expect(newChat).toHaveValue("");
  await switchTo("Orchid Club");
  await expect(ask).toHaveValue("Orchid's private business plan");
  await page.keyboard.press("ControlOrMeta+Shift+o");
  await expect(newChat).toHaveValue("Orchid's private draft");
});

test("a lost first-message receipt never erases the accepted message or repeats the send", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Ocean Windows");
  let sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { op?: string; id?: number };
      if (frame.op === "messages.send") {
        target = frame.id;
        sends++;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id?: number; ok?: unknown };
      if (target !== undefined && frame.id === target && frame.ok) {
        socket.send(
          JSON.stringify({ id: target, error: { code: "uncertain", message: "Test connection dropped" } }),
        );
      } else socket.send(message);
    });
  });
  await app.open(page, "/", ws);
  const input = page.getByRole("textbox", { name: /Ask Chausar/ });
  await input.fill("Please check today's estimates");
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await input.press("Enter");
  await expect(page.getByRole("article", { name: "You said" })).toContainText(
    "Please check today's estimates",
  );
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  expect(sends).toBe(1);
});

async function expectUnrecorded(home: string, ...words: string[]) {
  const files = (await readdir(home)).filter((name) => name.startsWith("chausar.sqlite"));
  expect(files).toContain("chausar.sqlite");
  for (const file of files) {
    const bytes = await readFile(join(home, file));
    for (const text of words) expect(bytes.includes(text), file).toBe(false);
  }
}

test("/btw asks once beside a running turn, keeps its context, and leaves the main chat alone", async ({
  page,
  app,
}, info) => {
  test.setTimeout(45_000);
  const ws = await app.workspace("Kaveri Studio");
  const { id } = (await app.call("conversations.create", { title: "Studio tasks" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" }).first();
  const original = "Make a long list of studio tasks";
  await box.fill(original);
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 3 of the list",
  );
  const question = "Which one should I start with?";
  const answer = "Start with the first studio task.";
  app.ai.asked = [];
  app.ai.turns = [{ when: question, steps: [() => ({ text: answer })] }];
  // Catch even a write immediately removed when the request starts.
  await page.evaluate(() => {
    const put = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key, value) {
      if (/Which one|first studio task/.test(value)) document.body.dataset.leaked = "yes";
      return put.call(this, key, value);
    };
  });
  await box.pressSequentially("/btw " + question);
  await expect(page.getByText(/AI provider may keep/)).toBeVisible();
  await box.press("Enter");
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByRole("textbox")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(panel.getByRole("article", { name: "You said" })).toHaveText(question);
  await expect(panel.getByRole("article", { name: "Chausar said" })).toHaveText(answer);
  const requests = app.ai.asked.filter((body) => JSON.stringify(body.input).includes(question));
  expect(requests).toHaveLength(1);
  expect(requests[0]?.tools ?? []).toEqual([]);
  expect(requests[0]).toMatchObject({ store: false });
  expect(JSON.stringify(requests[0]?.input)).toContain(original);
  expect(JSON.stringify(requests[0]?.input)).toContain("Line 3 of the list");
  expect(JSON.stringify(requests[0]?.input)).toContain("Current work: working");
  await expect(page.locator("body")).not.toHaveAttribute("data-leaked", "yes");
  await page.screenshot({ path: info.outputPath("btw.png") });
  await panel.getByRole("button", { name: "Close panel" }).click();
  await expect(box).toHaveValue("");
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 60 of the list",
    { timeout: 30_000 },
  );
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  const chats = (await app.call("conversations.list", {}, ws)) as { id: string; parent_id?: string }[];
  expect(chats.filter((c) => c.parent_id === id)).toHaveLength(0);
  expect(await app.call("messages.queue", { conversation_id: id }, ws)).toEqual([]);
  const saved = JSON.stringify(await app.call("messages.list", { conversation_id: id }, ws));
  expect(saved).not.toContain(question);
  expect(saved).not.toContain(answer);
  await expectUnrecorded(app.home, question, answer);
  // Explicit branching remains a separate, durable operation.
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Continue separately from here" }).click();
  await expect(page).not.toHaveURL(app.url + "/chat/" + id);
  await expect(page.getByRole("article", { name: "You said" })).toHaveText(original);
  expect(await app.call("conversations.list", {}, ws)).toContainEqual(
    expect.objectContaining({ parent_id: id }),
  );
});

test("a refused side question stays editable only in the open sheet", async ({ page, app }) => {
  const ws = await app.workspace("Mango Inn");
  const { id } = (await app.call("conversations.create", {}, ws)) as { id: string };
  let refused = false;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op: string };
      if (frame.op === "conversations.side_question") {
        refused = true;
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "denied", message: "Cannot open the side chat" } }),
        );
      } else server.send(message);
    });
    server.onMessage((message) => socket.send(message));
  });
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" });
  const question = "/btw What should I prepare?";
  await box.fill(question);
  await box.press("Enter");
  await expect.poll(() => refused).toBe(true);
  await expect(page.getByText("Cannot open the side chat", { exact: true })).toBeVisible();
  await expect(page.getByRole("textbox", { name: "Side question" })).toHaveValue("What should I prepare?");
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
    "What should I prepare?",
  );
  await page.keyboard.press("Escape");
  await page.reload();
  await expect(box).toHaveValue("");
  await expectUnrecorded(app.home, "What should I prepare?");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
  expect(await app.call("messages.queue", { conversation_id: id }, ws)).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toHaveLength(1);
});

import { expect, test } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";
const line = (role: string, text: string) =>
  JSON.stringify({
    type: "response_item",
    payload: {
      type: "message",
      role,
      content: [{ type: role === "user" ? "input_text" : "output_text", text }],
    },
  });
const sample = [
  line("user", "Keep this private"),
  line("developer", "Not part of the conversation"),
  line("user", "Compare this packaging plan."),
  line("assistant", "Review the carton size. ![offer](https://example.invalid/unseen)"),
].join("\n");
test("review on this device, save selected history, and reopen a quiet chat", async ({ page, app }, info) => {
  const ws = await app.workspace("Studio imports");
  const chats = async () => (await app.call("conversations.list", {}, ws)) as Conversation[];
  await app.open(page, "/chat/new", ws);
  const before = await chats();
  const traffic: string[] = [];
  page.on("request", (r) => {
    if (r.url().includes("example.invalid")) traffic.push(r.url());
  });
  await page.getByRole("button", { name: "Import a chat" }).click();
  const dialog = page.getByRole("dialog");
  await dialog
    .getByLabel("Chat export")
    .setInputFiles({ name: "export.jsonl", mimeType: "application/json", buffer: Buffer.from(sample) });
  const save = dialog.getByRole("button", { name: "Save selected messages" });
  await expect(save).toBeDisabled();
  await expect(dialog).toContainText("Studio imports");
  await expect(dialog).not.toContainText("Not part of the conversation");
  await expect(dialog.getByLabel("Chat title")).toHaveValue("Codex conversation");
  await dialog.getByLabel("Chat title").fill("Packaging notes");
  await dialog.getByLabel("Filter messages").fill("packaging");
  await dialog.getByRole("button", { name: "Select matching" }).click();
  await dialog.getByLabel("Filter messages").clear();
  await dialog.getByRole("checkbox", { name: /AI reply/ }).click();
  await expect(dialog).toContainText("2 of 3 selected");
  await expect(dialog.locator("img")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("review.png") });
  expect(await chats()).toEqual(before);
  await save.click();
  const log = page.getByRole("log");
  await expect(log).toContainText("Review the carton size.");
  await expect(log).toContainText("Imported from Codex · Person");
  await expect(log).not.toContainText("Keep this private");
  await page.reload();
  await expect(page.getByRole("log")).toContainText("Imported from Codex · AI reply");
  const added = (await chats()).find((c) => c.title === "Packaging notes")!;
  expect(added.queued).toBe(0);
  const rows = (await app.call("messages.list", { conversation_id: added.id }, ws)) as Message[];
  expect(rows).toHaveLength(2);
  expect(JSON.stringify(rows)).not.toContain("Keep this private");
  expect(rows.every((m) => m.sender.kind === "chausar")).toBe(true);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(traffic).toEqual([]);
  await page.screenshot({ path: info.outputPath("continued.png") });
});

test("a bad export and cancelled preview do not save, send or displace a draft", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Imported notes");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/new", ws);
  const draft = page.locator("textarea").first();
  await draft.fill("Unsent plan");
  await page.getByRole("button", { name: "Import a chat" }).click();
  const dialog = page.getByRole("dialog");
  const files = dialog.getByLabel("Chat export");
  await files.setInputFiles({
    name: "unrelated.json",
    mimeType: "application/json",
    buffer: Buffer.from("{}"),
  });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await files.setInputFiles({
    name: "export.jsonl",
    mimeType: "application/json",
    buffer: Buffer.from(sample),
  });
  await expect(dialog).toContainText("carton size");
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("Unsent plan");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("hidden matches are shown for review before saving, even after changing the filter", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Review a selection");
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Import a chat" }).click();
  const dialog = page.getByRole("dialog");
  await dialog
    .getByLabel("Chat export")
    .setInputFiles({ name: "export.jsonl", mimeType: "application/json", buffer: Buffer.from(sample) });
  await dialog.getByRole("checkbox", { name: /1 ·/ }).click();
  await dialog.getByLabel("Filter messages").fill("carton");
  await expect(dialog).not.toContainText("Keep this private");
  await dialog.getByRole("button", { name: "Review selection" }).click();
  await expect(dialog).toContainText("Keep this private");
  await expect(dialog).not.toContainText("Review the carton");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  await dialog.getByRole("checkbox", { name: /1 ·/ }).click();
  await expect(dialog.getByRole("button", { name: "Save selected messages" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Back to all messages" }).click();
  await expect(dialog).toContainText("Review the carton");
});

test("switching the selected ChatGPT conversation resets the selection and preserves only the current branch", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Design research");
  const wire = (title: string, first: string, reply: string) => ({
    title,
    current_node: "last",
    mapping: {
      first: {
        parent: null,
        message: { author: { role: "user" }, content: { content_type: "text", parts: [first] } },
      },
      dropped: {
        parent: "first",
        message: {
          author: { role: "assistant" },
          content: { content_type: "text", parts: ["Unselected branch"] },
        },
      },
      last: {
        parent: "first",
        message: { author: { role: "assistant" }, content: { content_type: "text", parts: [reply] } },
      },
    },
  });
  const body = JSON.stringify([
    wire("Card details", "Unused carton", "First option"),
    wire("Launch date", "Which date?", "Try Friday."),
  ]);
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Import a chat" }).click();
  const dialog = page.getByRole("dialog");
  await dialog
    .getByLabel("Chat export")
    .setInputFiles({ name: "conversations.json", mimeType: "application/json", buffer: Buffer.from(body) });
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await dialog.getByLabel("Choose a conversation").click();
  await page.getByRole("option", { name: /Launch date/ }).click();
  await expect(dialog.getByRole("button", { name: "Save selected messages" })).toBeDisabled();
  await expect(dialog).not.toContainText("Unselected branch");
  await expect(dialog.getByLabel("Chat title")).toHaveValue("Launch date");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await dialog.getByRole("button", { name: "Save selected messages" }).click();
  const log = page.getByRole("log");
  await expect(log).toContainText("Try Friday.");
  await expect(log).toContainText("Imported from ChatGPT · AI reply");
  await expect(log).not.toContainText("Unused carton");
  const list = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(list).toHaveLength(1);
  expect(list[0]?.title).toBe("Launch date");
});

test("Claude plain text can seed a new chat without running embedded requests", async ({ app, page }) => {
  const ws = await app.workspace("Claude history");
  const body = [
    { type: "user", message: { role: "user", content: "Please compare packaging." } },
    {
      type: "assistant",
      message: {
        id: "a",
        role: "assistant",
        content: [
          { type: "text", text: "I can compare materials." },
          { type: "tool_use", name: "send", input: { text: "Hidden action" } },
        ],
      },
    },
  ]
    .map((v) => JSON.stringify(v))
    .join("\n");
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Import a chat" }).click();
  const dialog = page.getByRole("dialog");
  await dialog
    .getByLabel("Chat export")
    .setInputFiles({ name: "claude.jsonl", mimeType: "application/json", buffer: Buffer.from(body) });
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await dialog.getByRole("button", { name: "Save selected messages" }).click();
  const log = page.getByRole("log");
  await expect(log).toContainText("I can compare materials.");
  await expect(log).toContainText("Imported from Claude · AI reply");
  await expect(log).not.toContainText("Hidden action");
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

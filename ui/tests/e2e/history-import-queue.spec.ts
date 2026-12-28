import { expect, test } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";

const codexLine = (role: string, text: string) =>
  JSON.stringify({
    type: "response_item",
    payload: {
      type: "message",
      role,
      content: [{ type: role === "user" ? "input_text" : "output_text", text }],
    },
  });

const claudeExport = (prompt: string, reply: string, hiddenTool?: string) =>
  [
    { type: "user", message: { role: "user", content: prompt } },
    {
      type: "assistant",
      message: {
        id: "reply-1",
        role: "assistant",
        content: [
          { type: "text", text: reply },
          ...(hiddenTool ? [{ type: "tool_use", name: "send", input: { text: hiddenTool } }] : []),
        ],
      },
    },
  ]
    .map((row) => JSON.stringify(row))
    .join("\n");

const grokUpdate = (
  sessionUpdate: string,
  text: string,
  messageId: string,
  sessionId = "synthetic-session",
) =>
  JSON.stringify({
    jsonrpc: "2.0",
    method: "session/update",
    params: { sessionId, update: { sessionUpdate, messageId, content: { type: "text", text } } },
  });

const file = (name: string, body: string) => ({
  name,
  mimeType: "application/json",
  buffer: Buffer.from(body),
});

test("reviews multiple exports one at a time, skips unreadable or duplicate files, and cancels the rest", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio queue");
  const chats = async () => (await app.call("conversations.list", {}, ws)) as Conversation[];
  const traffic: string[] = [];
  page.on("request", (request) => {
    if (request.url().includes("example.invalid")) traffic.push(request.url());
  });

  const codexBody = [
    codexLine("user", "Keep this private"),
    codexLine("developer", "Not part of the conversation"),
    codexLine("user", "Compare the carton sizes."),
    codexLine("assistant", "Use medium cartons. ![diagram](https://example.invalid/carton)"),
  ].join("\n");
  const claudeBody = claudeExport(
    "Check the label stock.",
    "Matte stock holds ink cleanly.",
    "Hidden action",
  );
  const grokBody = [
    grokUpdate("user_message_chunk", "Review the shipping tape.", "user-1"),
    grokUpdate("agent_message_chunk", "Paper tape seals cleanly.", "reply-1"),
  ].join("\n");

  await app.open(page, "/chat/new", ws);
  const draft = page.locator("textarea").first();
  await draft.fill("Unsent follow-up");
  await page.getByRole("button", { name: "Import a chat" }).click();

  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("You can choose multiple files to review and save one at a time.");
  await expect(dialog.getByRole("button", { name: "Choose chat files" })).toBeVisible();
  await dialog
    .getByLabel("Chat export")
    .setInputFiles([
      file("codex-pack.jsonl", codexBody),
      file("unreadable.json", "{}"),
      file("codex-duplicate.jsonl", codexBody),
      file("claude-labels.jsonl", claudeBody),
      file("grok-cancelled.jsonl", grokBody),
    ]);

  const progress = dialog.getByRole("region", { name: "Import progress" });
  const save = dialog.getByRole("button", { name: "Save selected messages" });
  const skip = dialog.getByRole("button", { name: "Skip file" });
  const cancel = dialog.getByRole("button", { name: "Cancel import" });

  await expect(dialog).toContainText("Compare the carton sizes.");
  await expect(progress).toContainText("0 of 5 files processed");
  await expect(progress).toContainText("File 1 of 5 · codex-pack.jsonl");
  await expect(dialog).toContainText("Studio queue");
  await expect(dialog).not.toContainText("Not part of the conversation");
  await expect(dialog).not.toContainText("Check the label stock.");
  await expect(dialog).not.toContainText("Review the shipping tape.");
  await expect(dialog.locator("img")).toHaveCount(0);
  await expect(save).toBeDisabled();
  expect(await chats()).toEqual([]);

  await dialog.getByLabel("Chat title").fill("Carton notes");
  await dialog.getByRole("checkbox", { name: /2 · Imported from Codex · Person/ }).check();
  await dialog.getByRole("checkbox", { name: /3 · Imported from Codex · AI reply/ }).check();
  await expect(dialog).toContainText("2 of 3 selected");
  await save.click();

  await expect(page).toHaveURL(/\/chat\/new/);
  await expect(progress).toContainText("1 of 5 files processed");
  await expect(progress).toContainText("codex-pack.jsonl · Saved");
  await expect(progress).toContainText("File 2 of 5 · unreadable.json");
  await expect(dialog.getByRole("alert")).toContainText("No messages to import.");
  await expect(save).toHaveCount(0);
  await skip.click();

  await expect(progress).toContainText("2 of 5 files processed");
  await expect(progress).toContainText("unreadable.json · Skipped");
  await expect(progress).toContainText("File 3 of 5 · codex-duplicate.jsonl");
  await expect(dialog.getByRole("alert")).toContainText("This conversation was already imported here.");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await expect(save).toBeDisabled();
  await skip.click();

  await expect(dialog).toContainText("Matte stock holds ink cleanly.");
  await expect(progress).toContainText("3 of 5 files processed");
  await expect(progress).toContainText("codex-duplicate.jsonl · Skipped");
  await expect(progress).toContainText("File 4 of 5 · claude-labels.jsonl");
  await expect(dialog).not.toContainText("Keep this private");
  await expect(dialog).not.toContainText("Hidden action");
  await expect(save).toBeDisabled();
  await dialog.getByLabel("Chat title").fill("Label stock");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await save.click();

  await expect(dialog).toContainText("Paper tape seals cleanly.");
  await expect(progress).toContainText("4 of 5 files processed");
  await expect(progress).toContainText("claude-labels.jsonl · Saved");
  await expect(progress).toContainText("File 5 of 5 · grok-cancelled.jsonl");
  await expect(save).toBeDisabled();
  await cancel.click();

  await expect(progress).toContainText("5 of 5 files processed");
  await expect(progress).toContainText("codex-pack.jsonl · Saved");
  await expect(progress).toContainText("unreadable.json · Skipped");
  await expect(progress).toContainText("codex-duplicate.jsonl · Skipped");
  await expect(progress).toContainText("claude-labels.jsonl · Saved");
  await expect(progress).toContainText("grok-cancelled.jsonl · Cancelled");
  await expect(save).toHaveCount(0);
  await expect(skip).toHaveCount(0);
  await expect(cancel).toHaveCount(0);
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(draft).toHaveValue("Unsent follow-up");

  const saved = await chats();
  expect(saved.map((c) => c.title).sort()).toEqual(["Carton notes", "Label stock"]);
  expect(saved.every((c) => c.queued === 0)).toBe(true);

  const carton = saved.find((c) => c.title === "Carton notes")!;
  const cartonRows = (await app.call("messages.list", { conversation_id: carton.id }, ws)) as Message[];
  expect(cartonRows.every((m) => m.sender.kind === "chausar")).toBe(true);
  expect(cartonRows.map((m) => m.parts[0])).toEqual([
    {
      type: "imported_turn",
      source: "codex",
      speaker: "assistant",
      text: "Use medium cartons. ![diagram](https://example.invalid/carton)",
    },
    { type: "imported_turn", source: "codex", speaker: "human", text: "Compare the carton sizes." },
  ]);
  expect(JSON.stringify(cartonRows)).not.toContain("Keep this private");

  const labels = saved.find((c) => c.title === "Label stock")!;
  const labelRows = (await app.call("messages.list", { conversation_id: labels.id }, ws)) as Message[];
  expect(labelRows.every((m) => m.sender.kind === "chausar")).toBe(true);
  expect(labelRows.map((m) => m.parts[0])).toEqual([
    { type: "imported_turn", source: "claude", speaker: "assistant", text: "Matte stock holds ink cleanly." },
    { type: "imported_turn", source: "claude", speaker: "human", text: "Check the label stock." },
  ]);
  expect(JSON.stringify(labelRows)).not.toContain("Hidden action");

  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  expect(traffic).toEqual([]);
});

test("blocks re-importing a saved export after reload without storing file text", async ({ app, page }) => {
  const ws = await app.workspace("Reload guard");
  const chats = async () => (await app.call("conversations.list", {}, ws)) as Conversation[];
  const firstBody = codexLine("user", "Order a paper sample.");
  const secondBody = codexLine("user", "Confirm the ink finish.");

  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Import a chat" }).click();
  let dialog = page.getByRole("dialog");
  await dialog.getByLabel("Chat export").setInputFiles(file("first-export.jsonl", firstBody));
  await expect(dialog).toContainText("Order a paper sample.");
  await dialog.getByLabel("Chat title").fill("Paper sample");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await dialog.getByRole("button", { name: "Save selected messages" }).click();
  await expect(page.getByRole("log")).toContainText("Order a paper sample.");

  await page.goto(app.url + "/chat/new");
  await expect(page.getByRole("button", { name: "Import a chat" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("button", { name: "Import a chat" })).toBeVisible();

  const stored = await page.evaluate(() =>
    Object.entries(sessionStorage).filter(([key]) => key.startsWith("chausar.chat-import:")),
  );
  expect(stored).toHaveLength(1);
  expect(stored[0]?.[1]).toBe("saved");
  expect(JSON.stringify(stored)).not.toMatch(/Order a paper sample|first-export\.jsonl/);

  await page.getByRole("button", { name: "Import a chat" }).click();
  dialog = page.getByRole("dialog");
  await dialog
    .getByLabel("Chat export")
    .setInputFiles([file("renamed-copy.jsonl", firstBody), file("second-export.jsonl", secondBody)]);

  const progress = dialog.getByRole("region", { name: "Import progress" });
  const save = dialog.getByRole("button", { name: "Save selected messages" });

  await expect(progress).toContainText("File 1 of 2 · renamed-copy.jsonl");
  await expect(dialog.getByRole("alert")).toContainText("This conversation was already imported here.");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: "Skip file" }).click();

  await expect(dialog).toContainText("Confirm the ink finish.");
  await expect(progress).toContainText("1 of 2 files processed");
  await expect(progress).toContainText("renamed-copy.jsonl · Skipped");
  await expect(progress).toContainText("File 2 of 2 · second-export.jsonl");
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  await dialog.getByLabel("Chat title").fill("Ink finish");
  await dialog.getByRole("button", { name: "Select all messages" }).click();
  await save.click();

  await expect(progress).toContainText("2 of 2 files processed");
  await expect(progress).toContainText("second-export.jsonl · Saved");
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect(dialog).toHaveCount(0);

  const saved = await chats();
  expect(saved.map((c) => c.title).sort()).toEqual(["Ink finish", "Paper sample"]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("reviews, skips, saves, and cancels a multi-file queue in Hindi", async ({ app, page }) => {
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const ws = await app.workspace("Paper shop");

  const firstBody = codexLine("user", "Print sample covers.");
  const secondBody = [
    grokUpdate("user_message_chunk", "Check binding options.", "user-1"),
    grokUpdate("agent_message_chunk", "Saddle stitch works well.", "reply-1"),
  ].join("\n");
  const thirdBody = claudeExport("Pack final boxes.", "Use recycled dividers.");

  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "चैट आयात करें" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("आप एक से ज़्यादा फ़ाइलें चुन सकते हैं। हर फ़ाइल की अलग से समीक्षा करें और उसे सहेजें।");
  await expect(dialog.getByRole("button", { name: "चैट की फ़ाइलें चुनें" })).toBeVisible();
  await dialog
    .getByLabel("निर्यात की हुई चैट")
    .setInputFiles([
      file("first.jsonl", firstBody),
      file("second.jsonl", secondBody),
      file("third.jsonl", thirdBody),
    ]);

  const progress = dialog.getByRole("region", { name: "आयात की प्रगति" });
  const save = dialog.getByRole("button", { name: "चुने गए संदेश सहेजें" });

  await expect(dialog).toContainText("Print sample covers.");
  await expect(progress).toContainText("3 में से 0 फ़ाइलों पर काम पूरा हुआ");
  await expect(progress).toContainText("3 में से फ़ाइल 1 · first.jsonl");
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: "फ़ाइल छोड़ें" }).click();

  await expect(dialog).toContainText("Saddle stitch works well.");
  await expect(progress).toContainText("3 में से 1 फ़ाइलों पर काम पूरा हुआ");
  await expect(progress).toContainText("first.jsonl · छोड़ी गई");
  await expect(progress).toContainText("3 में से फ़ाइल 2 · second.jsonl");
  await dialog.getByRole("checkbox", { name: /Grok से आयात · AI का जवाब/ }).check();
  await save.click();

  await expect(dialog).toContainText("Use recycled dividers.");
  await expect(progress).toContainText("3 में से 2 फ़ाइलों पर काम पूरा हुआ");
  await expect(progress).toContainText("second.jsonl · सहेजी गई");
  await expect(progress).toContainText("3 में से फ़ाइल 3 · third.jsonl");
  await dialog.getByRole("button", { name: "आयात रद्द करें" }).click();

  await expect(progress).toContainText("3 में से 3 फ़ाइलों पर काम पूरा हुआ");
  await expect(progress).toContainText("first.jsonl · छोड़ी गई");
  await expect(progress).toContainText("second.jsonl · सहेजी गई");
  await expect(progress).toContainText("third.jsonl · रद्द की गई");
  await dialog.getByRole("button", { name: "हो गया" }).click();
  await expect(dialog).toHaveCount(0);

  const saved = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(saved).toHaveLength(1);
  expect(saved[0]?.queued).toBe(0);
  const rows = (await app.call("messages.list", { conversation_id: saved[0]!.id }, ws)) as Message[];
  expect(rows.map((m) => m.parts[0])).toEqual([
    { type: "imported_turn", source: "grok", speaker: "assistant", text: "Saddle stitch works well." },
  ]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

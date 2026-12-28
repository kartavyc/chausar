import { DatabaseSync } from "node:sqlite";
import type { Conversation, ConversationContext, ContextPolicy } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("inspect actual context and reuse, set summary timing, and wait for the next request", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sales desk");
  const chat = (await app.call("conversations.create", { title: "Draft the proposal" }, ws)) as Conversation;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at) VALUES(?,?,?,'scripted',0,?,?)",
    ).run(
      chat.id,
      chat.agent_ids[0]!,
      "openai",
      JSON.stringify({
        context_tokens: 51000,
        context_window: 100000,
        input_tokens: 700,
        cached_tokens: 480,
        output_tokens: 50,
      }),
      Date.now(),
    );
  } finally {
    db.close();
  }
  await app.open(page, "/chat/" + chat.id, ws);
  await page.getByRole("button", { name: "51% full" }).click();
  const popup = page.getByRole("dialog", { name: "Chat history and AI usage" });
  await expect(popup.getByText("480 of those reused from cache")).toBeVisible();
  await expect(popup.getByText("700 read")).toBeVisible();
  await expect(popup.getByText("50 written")).toBeVisible();
  await popup.locator("summary").filter({ hasText: "Automatic summaries" }).click();
  await expect(popup.getByText("Applies to all chats in this workspace.")).toBeVisible();
  const select = popup.getByRole("combobox", { name: "Summary timing for this workspace" });
  await select.click();
  await page.getByRole("option", { name: "Earlier", exact: true }).click();
  await expect(popup.getByText(/At 65% of a reported context limit/)).toBeVisible();
  const saved = async () =>
    ((await app.call("conversations.context_policy", {}, ws)) as ContextPolicy).timing;
  await expect.poll(saved).toBe("earlier");
  await page.screenshot({ path: info.outputPath("usage.png"), animations: "disabled" });
  await popup.getByRole("button", { name: "Shorten history before the next reply" }).click();
  await expect(popup.getByText("Waiting for the next fresh request on this connection.")).toBeVisible();
  await expect(popup.getByText("Request queued. Your messages stay here.")).toBeVisible();
  await expect(popup.getByText("AI summary of earlier messages")).toHaveCount(0);
  const view = (await app.call("conversations.context", { id: chat.id }, ws)) as ConversationContext;
  expect(view.agents[0]?.compact_next).toBe(true);
  expect(view.summary).toBeFalsy();
  await page.keyboard.press("Escape");
  await expect(popup).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 840 });
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Chat history and AI usage" }).click();
  await expect(popup.getByText("Waiting for the next fresh request on this connection.")).toBeVisible();
  await expect(popup.getByRole("button", { name: "Shorten history before the next reply" })).toHaveCount(0);
  expect(await popup.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: info.outputPath("usage-mobile.png"), animations: "disabled" });
});

test("small chats can inspect history without a made-up limit or a new request", async ({ app, page }) => {
  const ws = await app.workspace("Empty desk");
  const chat = (await app.call("conversations.create", { title: "New plan" }, ws)) as Conversation;
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(page.getByRole("button", { name: "Chat history and AI usage" })).toBeVisible();
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Chat history and AI usage" }).click();
  const popup = page.getByRole("dialog", { name: "Chat history and AI usage" });
  await expect(popup.getByText(/About 0 tokens of recent messages/)).toBeVisible();
  await expect(popup.getByText(/% full/)).toHaveCount(0);
  await expect(popup.getByRole("button", { name: "Shorten history before the next reply" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await app.open(page, "/settings/ai", ws);
  await page.locator("summary").filter({ hasText: "Automatic summaries" }).click();
  await expect(page.getByText(/At 80% of a reported context limit/)).toBeVisible();
});

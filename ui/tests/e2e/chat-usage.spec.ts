import { DatabaseSync } from "node:sqlite";
import type { Conversation, ConversationContext, ContextPolicy } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("inspect actual context and reuse, set summary timing, and wait for the next request", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sales desk");
  const chat = (await app.call("conversations.create", { title: "Draft the proposal" }, ws)) as Conversation;
  const agent = chat.agent_ids[0]!;
  const earlier = "Outline the proposal for a two-week pilot.";
  const latest = "Keep the pricing section separate.";
  const history = [
    ["owner", earlier],
    ["agent", "The outline covers goals, milestones, and pricing."],
    ["owner", latest],
  ] as const;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const now = Date.now();
    const message = db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at)
       VALUES(?,?,?,?,?,'complete',?,?,?)`,
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    for (const [index, [sender, text]] of history.entries()) {
      const id = `msg_${chat.id}_${index}`;
      message.run(id, ws, chat.id, sender, sender === "agent" ? agent : null, text, now, now);
      part.run(id, JSON.stringify({ type: "text", text }));
    }
    // The HTTP fixture is stateless. The older exchange makes a summary possible.
    db.prepare(
      "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at) VALUES(?,?,?,NULL,0,?,?)",
    ).run(
      chat.id,
      agent,
      "openai",
      JSON.stringify({
        context_tokens: 61000,
        context_window: 100000,
        input_tokens: 700,
        cached_tokens: 480,
        output_tokens: 50,
      }),
      now,
    );
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  app.ai.asked = [];
  const context = async () =>
    (await app.call("conversations.context", { id: chat.id }, ws)) as ConversationContext;
  await app.open(page, "/chat/" + chat.id, ws);
  await page.getByRole("button", { name: "61% full" }).click();
  const popup = page.getByRole("dialog", { name: "Chat history and AI usage" });
  await expect(popup.getByText("480 of those reused from cache")).toBeVisible();
  await expect(popup.getByText("700 read")).toBeVisible();
  await expect(popup.getByText("50 written")).toBeVisible();
  const shorten = popup.getByRole("button", { name: "Shorten history before the next reply" });
  await expect(shorten).toBeEnabled();
  const earlyWarning = popup.getByText(/A long message could take this chat past 65%/);
  await expect(earlyWarning).toHaveCount(0);
  await popup.locator("summary").filter({ hasText: "Automatic summaries" }).click();
  await expect(
    popup.getByText("Applies unless you choose a different timing for an account in AI settings."),
  ).toBeVisible();
  const select = popup.getByRole("combobox", { name: "Summary timing for this workspace" });
  await select.click();
  await page.getByRole("option", { name: "Earlier", exact: true }).click();
  await expect(
    popup.getByText(/Around 65% of the context limit the AI reports, or above about 24,000 tokens/),
  ).toBeVisible();
  const saved = async () =>
    ((await app.call("conversations.context_policy", {}, ws)) as ContextPolicy).timing;
  await expect.poll(saved).toBe("earlier");
  await expect(earlyWarning).toBeVisible();
  const before = await context();
  expect(before.can_compact).toBe(true);
  expect(before.agents[0]).toMatchObject({ compact_next: false, session: false, percent: 61 });
  await expect(shorten).toBeEnabled();
  await page.screenshot({ path: info.outputPath("usage.png"), animations: "disabled" });
  await shorten.click();
  await expect(earlyWarning).toHaveCount(0);
  await expect(popup.getByText("Waiting for chat history to be shortened.")).toBeVisible();
  await expect(popup.getByText("Request queued. Your messages stay here.")).toBeVisible();
  await expect(popup.getByText("AI summary of earlier messages")).toHaveCount(0);
  const view = await context();
  expect(view.agents[0]?.compact_next).toBe(true);
  expect(view.summary).toBeFalsy();
  await page.keyboard.press("Escape");
  await expect(popup).toHaveCount(0);
  await expect(page.getByText(earlier, { exact: true })).toBeVisible();
  await expect(page.getByText(latest, { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 840 });
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Chat history and AI usage" }).click();
  await expect(popup.getByText("Waiting for chat history to be shortened.")).toBeVisible();
  await expect(shorten).toHaveCount(0);
  expect(app.ai.asked).toEqual([]);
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
  await expect(
    page.getByText(/Around 80% of the context limit the AI reports, or above about 36,000 tokens/),
  ).toBeVisible();
});

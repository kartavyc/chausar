import { DatabaseSync } from "node:sqlite";
import { test, expect, reviewModel, reviewProvider, type Stage } from "./fixtures";
import type { Conversation, Message, ReviewStatus } from "../../src/contracts";

async function allowReviews(app: Stage, ws: string, agent_id: string) {
  await app.call("agents.update", { id: agent_id, provider_id: reviewProvider, model: reviewModel }, ws);
  const before = (await app.call("agents.background_reviews", { agent_id }, ws)) as ReviewStatus;
  expect(before.selection).toMatchObject({ model: reviewModel });
  await app.call(
    "agents.set_background_reviews",
    {
      previous: before.revision,
      enable: {
        agent_id,
        seen: before.selection!.seen,
        daily_limit: { minor: 10, currency: "USD" },
        allow_reviews: true,
        proactive_messages: false,
      },
    },
    ws,
  );
}

test("a suggested question is optional, can be accepted with Tab and never sends itself", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Question test");
  const chat = (await app.call("conversations.create", { title: "Delivery costs" }, ws)) as Conversation;
  const id = chat.id;
  const list = async () => (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  const text = "Compare the two packaging options.";
  const suggestion = "What would a smaller box cost?";
  let samples = 0;
  app.ai.turns.push({
    when: "last question",
    steps: [
      () => {
        samples++;
        return { text: suggestion };
      },
    ],
  });
  await app.call("messages.send", { conversation_id: id, text }, ws);
  await expect
    .poll(async () => (await list()).some((m) => m.sender.kind === "agent" && m.state === "complete"))
    .toBe(true);
  await app.open(page, "/chat/" + id, ws);
  const ask = page.getByRole("button", { name: "Suggest a follow-up", exact: true });
  await expect(ask).toBeVisible();
  expect(samples).toBe(0);
  await ask.click();
  const proposed = page.getByRole("button", { name: new RegExp("What would a smaller box") });
  await expect(proposed).toBeVisible();
  await expect(
    page.getByRole("button", { name: "Set up background reviews for automatic suggestions" }),
  ).toBeVisible();
  await expect(page.getByRole("checkbox", { name: "Suggest after each reply here" })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("suggestion.png") });
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await expect(box).toHaveValue("");
  await box.press("Tab");
  await expect(box).toHaveValue(suggestion);
  await expect(proposed).toHaveCount(0);
  const messages = await list();
  expect(messages).toHaveLength(2);
  expect(samples).toBe(1);
  const question_id = messages.find((m) => m.sender.kind === "owner")!.id;
  const reply_id = messages.find((m) => m.sender.kind === "agent")!.id;
  expect(
    await app.call("conversations.suggest", { conversation_id: id, question_id, reply_id }, ws),
  ).toBeNull();
  await box.fill("My own question");
  await box.press("Enter");
  await expect.poll(async () => (await list()).length).toBeGreaterThan(2);
  expect(
    await app.call("conversations.suggest", { conversation_id: id, question_id, reply_id }, ws),
  ).toBeNull();
  expect(samples).toBe(1);
});

test("a saved chat opt-in still allows manual suggestions when background reviews are unavailable", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Manual fallback");
  const chat = (await app.call("conversations.create", { title: "Box sizes" }, ws)) as Conversation;
  await app.call("conversations.set_suggestions", { conversation_id: chat.id, enabled: true }, ws);
  let samples = 0;
  app.ai.turns.push({
    when: "last question",
    steps: [
      () => {
        samples++;
        return { text: "What size fits the shelf?" };
      },
    ],
  });
  await app.call("messages.send", { conversation_id: chat.id, text: "I need some boxes." }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(page.getByRole("checkbox", { name: "Suggest after each reply here" })).toBeChecked();
  await expect(
    page.getByRole("button", { name: "Set up background reviews for automatic suggestions" }),
  ).toBeVisible();
  expect(samples).toBe(0);
  await page.getByRole("button", { name: "Suggest a follow-up", exact: true }).click();
  await expect(page.getByRole("button", { name: /What size fits the shelf/ })).toBeVisible();
  expect(samples).toBe(1);
});

test("suggestions wait for opt-in and a dismissed suggestion stays dismissed after a refresh", async ({
  reviewApp: app,
  page,
}) => {
  const ws = await app.workspace("Next steps");
  const chat = (await app.call("conversations.create", { title: "New order" }, ws)) as Conversation;
  await allowReviews(app, ws, chat.agent_ids[0]!);
  let samples = 0;
  app.ai.turns.push({
    when: "last question",
    steps: [() => ({ text: ++samples === 1 ? "What are our options?" : "Which package is lighter?" })],
  });
  const send = (text: string) => app.call("messages.send", { conversation_id: chat.id, text }, ws);
  await send("I have a large order.");
  await app.open(page, "/chat/" + chat.id, ws);
  const ask = page.getByRole("button", { name: "Suggest a follow-up", exact: true });
  await ask.click();
  await expect(page.getByRole("button", { name: /What are our options/ })).toBeVisible();
  await page.getByText("Suggest after each reply here", { exact: true }).click();
  await expect(page.getByRole("checkbox", { name: "Suggest after each reply here" })).toBeChecked();
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Please compare the weights.");
  await box.press("Enter");
  const offer = page.getByRole("button", { name: /Which package is lighter/ });
  await expect(offer).toBeVisible();
  expect(samples).toBe(2);
  await box.press("Escape");
  await expect(offer).toHaveCount(0);
  await expect(box).toHaveValue("");
  await page.reload();
  await expect(box).toBeVisible();
  await expect(offer).toHaveCount(0);
  await box.fill("I have my own idea.");
  await expect(box).toHaveValue("I have my own idea.");
  expect(samples).toBe(2);
});

test("an opted-in chat prepares its question while the owner is away", async ({ reviewApp: app, page }) => {
  const ws = await app.workspace("Away from the chat");
  const { id, agent_ids } = (await app.call(
    "conversations.create",
    { title: "Box sizes" },
    ws,
  )) as Conversation;
  await allowReviews(app, ws, agent_ids[0]!);
  const other = (await app.call("conversations.create", { title: "Invoices" }, ws)) as Conversation;
  const list = async () => (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  let samples = 0;
  const suggestion = "Which size fits the shelf?";
  app.ai.turns.push({
    when: "last question",
    steps: [
      () => {
        samples++;
        return { text: suggestion };
      },
    ],
  });
  await app.call("messages.send", { conversation_id: id, text: "I need some boxes." }, ws);
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "Suggest a follow-up", exact: true }).click();
  const toggle = page.getByRole("checkbox", { name: "Suggest after each reply here" });
  await toggle.click();
  await expect(toggle).toBeChecked();
  expect(samples).toBe(1);

  await page.goto(app.url + "/chat/" + other.id);
  await app.call("messages.send", { conversation_id: id, text: "Compare the sizes." }, ws);
  await expect.poll(() => samples).toBe(2);
  const offer = page.getByRole("button", { name: /Which size fits the shelf/ });
  await expect(offer).toHaveCount(0);
  await page.clock.setFixedTime(new Date(Date.now() + 180_000));
  await page.goto(app.url + "/chat/" + id);
  await expect(offer).toBeVisible();
  await page.reload();
  await expect(offer).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(suggestion);
  await toggle.click();
  await expect(toggle).toHaveCount(0);
  await expect(offer).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("textbox", { name: /Message Chausar/ })).toBeVisible();
  await expect(offer).toHaveCount(0);
  expect(await list()).toHaveLength(4);
  expect(samples).toBe(2);
  const db = new DatabaseSync(app.home + "/chausar.sqlite", { readOnly: true });
  try {
    const rows = db
      .prepare("SELECT count(*) AS n FROM usage_records WHERE workspace_id=? AND turn=400000 GROUP BY run_id")
      .all(ws);
    expect(rows.map((r) => r.n)).toEqual([1, 1]);
  } finally {
    db.close();
  }
});

test("local follow-ups work without review permission and never make an extra request", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local estimates");
  const { id } = (await app.call("conversations.create", { title: "Delivery" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: id, text: "Compare delivery options." }, ws);
  await app.open(page, "/chat/" + id, ws);
  const local = page.getByRole("checkbox", { name: /without another AI request/ });
  await expect(local).not.toBeChecked();
  await local.click();
  await expect(local).toBeChecked();
  const text = "How long does the small box take?";
  app.ai.turns.push({ when: text, steps: [() => ({ text: "Delivery takes 3 days." })] });
  app.ai.asked = [];
  try {
    const box = page.getByRole("textbox", { name: /Message Chausar/ });
    await box.fill(text);
    await box.press("Enter");
    const draft = "What could make it take longer than 3 days?";
    await expect(page.getByRole("button", { name: /What could make it take longer/ })).toBeVisible();
    await box.press("Tab");
    await expect(box).toHaveValue(draft);
    expect(app.ai.asked).toHaveLength(1);
    expect(await app.call("messages.list", { conversation_id: id }, ws)).toHaveLength(4);
    expect(((await app.call("agents.background_reviews", {}, ws)) as ReviewStatus).counted_micros).toBe(0);
  } finally {
    app.ai.asked = null;
  }
});

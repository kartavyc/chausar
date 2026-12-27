import { test, expect } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";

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
test("suggestions wait for opt-in and a dismissed suggestion stays dismissed after a refresh", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Next steps");
  const chat = (await app.call("conversations.create", { title: "New order" }, ws)) as Conversation;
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

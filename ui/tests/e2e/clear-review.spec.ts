import type { Conversation, Memory } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";
import type { Page } from "@playwright/test";

const words = "Please prepare the class list. We plan classes every Monday morning.";
const answer = "The class list is ready.";
const learned = "Classes are planned every Monday morning.";

async function prepare(app: Stage, page: Page) {
  const ws = await app.workspace("Fictional class workshop");
  const chat = (await app.call("conversations.create", { title: "Class planning" }, ws)) as Conversation;
  app.ai.turns.push({ when: words, steps: [() => ({ text: answer })] });
  await app.call("messages.send", { conversation_id: chat.id, text: words }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  await expect(page.getByText(answer).first()).toBeVisible();
  app.ai.turns.push({
    when: "What was said:",
    steps: [
      () => ({
        text: JSON.stringify({
          memories: [{ text: learned, kind: "fact", subject: null, quote: null }],
          skill: null,
        }),
      }),
    ],
  });
  app.ai.asked = [];
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Clear conversation", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Clear this conversation?" });
  await expect(dialog).toContainText("1 completed reply");
  await expect(dialog).toContainText("Optional. Nothing is reviewed unless you choose Review now.");
  const requests = () =>
    app.ai.asked?.filter((r) => JSON.stringify(r.input).includes("What was said:")) ?? [];
  const messages = () => app.call("messages.list", { conversation_id: chat.id }, ws);
  const memories = () => app.call("memory.list", {}, ws) as Promise<Memory[]>;
  return { chat, dialog, requests, messages, memories };
}

test("a chosen review keeps its memory when the conversation is cleared", async ({ app, page }) => {
  const { chat, dialog, requests, messages, memories } = await prepare(app, page);
  await expect(dialog).toContainText("AI credits");
  expect(requests()).toHaveLength(0);
  await dialog.getByRole("button", { name: "Review now" }).click();
  await expect(
    dialog.getByText("The review finished. Anything it saved stays after you clear."),
  ).toBeVisible();
  await expect(dialog.getByText(learned, { exact: true })).toBeVisible();
  expect(requests()).toHaveLength(1);
  expect(requests()[0]?.tools ?? []).toHaveLength(0);
  expect(JSON.stringify(await messages())).toContain(words);
  await dialog.getByRole("button", { name: "Clear conversation", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(messages).toEqual([]);
  expect((await memories()).filter((m) => m.text === learned)).toMatchObject([
    { origin: { conversation_id: chat.id } },
  ]);
});

test("clearing without choosing review does not send the chat for review", async ({ app, page }) => {
  const { dialog, requests, messages, memories } = await prepare(app, page);
  expect(requests()).toHaveLength(0);
  await dialog.getByRole("button", { name: "Clear conversation", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect.poll(messages).toEqual([]);
  expect(requests()).toHaveLength(0);
  expect((await memories()).filter((m) => m.text === learned)).toEqual([]);
});

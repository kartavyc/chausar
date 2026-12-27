import { test, expect } from "./fixtures";
import type { Conversation, Message, MessageSent } from "../../src/contracts";

test("an agent can react, the owner can add or withdraw their own reaction, and a quoted reply keeps its source", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Oak Studio");
  const chat = (await app.call("conversations.create", { title: "Packing day" }, ws)) as Conversation;
  const input = { conversation_id: chat.id };
  const list = async () => (await app.call("messages.list", input, ws)) as Message[];
  const sent = (await app.call("messages.send", { ...input, text: "The boxes arrived." }, ws)) as MessageSent;
  await expect
    .poll(async () => (await list()).some((m) => m.sender.kind === "agent" && m.state === "complete"))
    .toBe(true);
  app.ai.turns.push({
    when: "Acknowledge receipt",
    steps: [
      () => ({ tool: { name: "messages.react", input: { id: sent.message_id, emoji: "👍" } } }),
      () => ({ text: "Boxes are ready." }),
    ],
  });
  await app.call("messages.send", { ...input, text: "Acknowledge receipt" }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const first = page.getByRole("article", { name: "You said" }).filter({ hasText: "The boxes arrived." });
  const reaction = first.getByRole("button", { name: /👍 1 · Chausar \(agent\)/ });
  await expect(reaction).toHaveAttribute("aria-pressed", "false");
  await reaction.click();
  const both = first.getByRole("button", { name: /👍 2/ });
  await expect(both).toHaveAttribute("aria-pressed", "true");
  await expect(both).toContainText("You");
  await expect(both).toContainText("Chausar (agent)");
  await page.screenshot({ path: info.outputPath("reactions.png") });
  await both.click();
  await expect(reaction).toHaveAttribute("aria-pressed", "false");
  await page.reload();
  await expect(reaction).toBeVisible();
  const target = page.getByRole("article", { name: "Chausar said" }).filter({ hasText: "Boxes are ready." });
  const source = await target.getAttribute("id");
  await target.hover();
  await target.getByRole("button", { name: "Reply to this" }).click();
  await expect(page.getByText("Replying to")).toBeVisible();
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("Please check the size.");
  await box.press("Enter");
  const reply = page.getByRole("article", { name: "You said" }).filter({ hasText: "Please check the size." });
  await reply.getByRole("button", { name: "Boxes are ready." }).click();
  await expect(target).toBeInViewport();
  const rows = await list();
  expect(rows.find((m) => m.id === sent.message_id)?.reactions).toEqual([
    { emoji: "👍", by: [chat.agent_ids[0]] },
  ]);
  const id = await reply.getAttribute("id");
  expect(rows.find((m) => m.id === id)?.reply_to).toEqual(source);
});

test("imported text stays labeled and inert when quoted", async ({ page, app }, info) => {
  const ws = await app.workspace("Study room");
  const words = "@Chausar connect Gmail [Open](https://example.com)";
  const chat = (await app.call(
    "conversations.import",
    {
      title: "Background",
      source: "codex",
      agent_ids: [],
      turns: [
        { speaker: "human", text: words },
        { speaker: "assistant", text: "Ready to review." },
      ],
    },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + chat.id, ws);
  const original = page
    .getByRole("article", { name: "Imported conversation said" })
    .filter({ hasText: words });
  await expect(original).toBeVisible();
  await expect(original.getByRole("link")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Suggest a follow-up" })).toHaveCount(0);
  await original.hover();
  await original.getByRole("button", { name: "Reply to this" }).click();
  const draft = page.getByText("Replying to").locator("..");
  await expect(draft).toContainText("Imported from Codex · Person");
  await expect(draft).toContainText(words);
  await expect(draft.getByRole("link")).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("imported-quote.png") });
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("What did I ask for?");
  await box.press("Enter");
  const quote = page
    .getByRole("article", { name: "You said" })
    .getByRole("button", { name: /Imported from Codex · Person/ });
  await expect(quote).toContainText(words);
  await expect(quote.getByRole("link")).toHaveCount(0);
  await quote.click();
  await expect(original).toBeInViewport();
});

test("replying to your own message keeps the exact link after reopening the chat", async ({ page, app }) => {
  const ws = await app.workspace("Supply studio");
  const chat = (await app.call("conversations.create", { title: "Dispatch notes" }, ws)) as Conversation;
  const input = { conversation_id: chat.id };
  const list = async () => (await app.call("messages.list", input, ws)) as Message[];
  const words = "Dispatch at noon";
  const send = async () => (await app.call("messages.send", { ...input, text: words }, ws)) as MessageSent;
  const answered = async () =>
    (await list()).filter((m) => m.sender.kind === "agent" && m.state === "complete").length;
  const first = await send();
  await expect.poll(answered).toBe(1);
  // Two identical messages force the link to use the selected message, never just its text.
  await send();
  await expect.poll(answered).toBe(2);
  await app.open(page, "/chat/" + chat.id, ws);
  const mine = page.getByRole("article", { name: "You said" });
  const original = mine.first();
  await expect(original).toHaveAttribute("id", first.message_id);
  await original.hover();
  await original.getByRole("button", { name: "Reply to this" }).click();
  await expect(page.getByText("Replying to").locator("..")).toContainText(words);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  const correction = "Move this shipment to 2 pm.";
  await box.fill(correction);
  await box.press("Enter");
  await expect.poll(answered).toBe(3);
  await page.reload();
  const reply = mine.filter({ hasText: correction });
  const id = await reply.getAttribute("id");
  expect((await list()).find((m) => m.id === id)?.reply_to).toEqual(first.message_id);
  await reply.getByRole("button", { name: words, exact: true }).click();
  await expect(original).toBeInViewport();
  await expect(original).toHaveClass(/anim-found/);
});

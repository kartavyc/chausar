import type { Page } from "@playwright/test";
import type { Conversation, Message, MessageSent, Run } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const packing = { text: "नमूना: Pack the blue cards 📦 before lunch.", excerpt: "blue cards 📦" };
const delivery = { text: "Use the east door for Friday deliveries.", excerpt: "east door" };
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const message = (page: Page, id: string) => page.locator(`article[id="${id}"]`);
const draft = (page: Page) => page.getByRole("textbox", { name: /^Message Chausar/ });
const passages = (page: Page) => page.getByRole("list", { name: "Quoted passages", exact: true });
const commentFor = (page: Page, position: number) =>
  passages(page).getByRole("textbox", { name: `Comment for passage ${position}`, exact: true });
const sentReply = (page: Page, text: string) =>
  page.getByRole("article", { name: "You said", exact: true }).filter({ hasText: text });

async function quoteChat(app: Stage, page: Page, title: string) {
  const workspace = await app.workspace(title);
  const chat = (await app.call("conversations.create", { title }, workspace)) as Conversation;
  const input = { conversation_id: chat.id };
  const list = () => app.call("messages.list", input, workspace) as Promise<Message[]>;
  const get = (id: string) => app.call("messages.get", { id }, workspace) as Promise<Message>;
  const seed = async (text: string) => {
    const sent = (await app.call("messages.send", { ...input, text }, workspace)) as MessageSent;
    await expect
      .poll(async () => ((await app.call("runs.get", { id: sent.run_id }, workspace)) as Run).state)
      .toBe("done");
    return get(sent.message_id);
  };
  const first = await seed(packing.text);
  const second = await seed(delivery.text);
  await app.open(page, `/chat/${chat.id}`, workspace);
  return { workspace, first, second, list, get };
}

async function selectPassage(page: Page, source: { text: string; excerpt: string }) {
  const picker = page.getByRole("dialog", { name: "Quote a passage", exact: true });
  const text = picker.getByRole("textbox", { name: "Original message text 1", exact: true });
  const add = picker.getByRole("button", { name: "Add passage", exact: true });
  await expect(text).toHaveValue(source.text);
  await expect(add).toBeDisabled();
  await text.focus();
  await text.evaluate((node: HTMLTextAreaElement, excerpt) => {
    const start = node.value.indexOf(excerpt);
    if (start < 0) throw new Error("The requested passage is missing from the original message");
    node.setSelectionRange(start, start);
  }, source.excerpt);
  for (const _character of source.excerpt) await text.press("Shift+ArrowRight");
  await add.click();
  await expect(picker).toBeHidden();
}

async function addPassage(page: Page, id: string, source: { text: string; excerpt: string }) {
  await message(page, id).getByRole("button", { name: "Quote a passage", exact: true }).click();
  await selectPassage(page, source);
}

async function fillComment(page: Page, position: number, comment: string, body: string) {
  const field = commentFor(page, position);
  await field.fill(comment);
  await expect(field).toBeFocused();
  await expect(field).toHaveValue(comment);
  await expect(draft(page)).toHaveValue(body);
}

function savedPassage(origin: Message, source: { text: string; excerpt: string }, comment: string) {
  const start = Buffer.byteLength(source.text.slice(0, source.text.indexOf(source.excerpt)));
  return {
    type: "message_quote",
    quote: {
      message_id: origin.id,
      revision: origin.updated_at,
      part: 0,
      start,
      end: start + Buffer.byteLength(source.excerpt),
      comment,
    },
  };
}

test("two passages and their comments survive draft recovery and link to both originals after reload", async ({
  app,
  page,
}) => {
  const { first, second, get } = await quoteChat(app, page, "Friday stall setup");
  const words = "Put both details on the stall checklist.";
  const doorComment = "Use this for the delivery sign.";
  const cardComment = "Put these in the welcome packs.";

  await draft(page).fill(words);
  // Quote in reverse transcript order so the saved draft has to retain selection order.
  await addPassage(page, second.id, delivery);
  await fillComment(page, 1, doorComment, words);
  await addPassage(page, first.id, packing);
  await fillComment(page, 2, cardComment, words);
  await expect(passages(page).locator("blockquote")).toHaveText([delivery.excerpt, packing.excerpt]);
  await button(page, "Set aside").click();
  await expect(draft(page)).toHaveValue("");
  await expect(passages(page)).toHaveCount(0);

  await page.reload();
  await expect(draft(page)).toHaveValue("");
  await button(page, "Saved drafts (1)").click();
  const shelf = page.getByRole("dialog", { name: "Saved drafts", exact: true });
  await expect(shelf.getByText("Quoted passages (2)", { exact: true })).toBeVisible();
  await shelf.getByRole("button", { name: "Open draft", exact: true }).click();
  await expect(draft(page)).toHaveValue(words);
  await expect(passages(page).locator("blockquote")).toHaveText([delivery.excerpt, packing.excerpt]);
  await expect(commentFor(page, 1)).toHaveValue(doorComment);
  await expect(commentFor(page, 2)).toHaveValue(cardComment);

  await button(page, "Send").click();
  const reply = sentReply(page, words);
  await expect(reply.locator("blockquote")).toHaveText([delivery.excerpt, packing.excerpt]);
  const id = (await reply.getAttribute("id"))!;

  await page.reload();
  await expect(reply).toHaveCount(1);
  await expect(reply).toHaveAttribute("id", id);
  const excerpts = reply.locator("blockquote");
  await expect(excerpts).toHaveText([delivery.excerpt, packing.excerpt]);
  await expect(draft(page)).toHaveValue("");
  await expect(passages(page)).toHaveCount(0);
  await expect(button(page, "Saved drafts (1)")).toHaveCount(0);

  const saved = await get(id);
  expect(saved.reply_to).toBeNull();
  expect(saved.parts.filter((part) => part.type === "text")).toEqual([{ type: "text", text: words }]);
  expect(saved.parts.filter((part) => String(part.type) === "message_quote")).toEqual([
    savedPassage(second, delivery, doorComment),
    savedPassage(first, packing, cardComment),
  ]);

  await expect(reply.getByRole("button", { name: "Go to original message", exact: true })).toHaveCount(2);
  for (const [index, { origin, comment }] of [
    { origin: second, comment: doorComment },
    { origin: first, comment: cardComment },
  ].entries()) {
    const quote = excerpts.nth(index).locator("..");
    await expect(quote.getByText(comment, { exact: true })).toBeVisible();
    await quote.getByRole("button", { name: "Go to original message", exact: true }).click();
    await expect(message(page, origin.id)).toHaveClass(/\banim-found\b/);
    await expect(message(page, origin.id)).toBeInViewport();
  }
});

test("a changed source blocks delivery until reviewed and a deleted original no longer supplies an excerpt", async ({
  app,
  page,
}) => {
  const { workspace, first, second, list } = await quoteChat(app, page, "Revised stall setup");
  const words = "Update the stall checklist from these notes.";
  const keepComment = "Put these in the welcome packs.";
  const dropComment = "Leave this for the delivery team.";

  await draft(page).fill(words);
  await addPassage(page, first.id, packing);
  await fillComment(page, 1, keepComment, words);
  await addPassage(page, second.id, delivery);
  await fillComment(page, 2, dropComment, words);

  // Change the original through the engine, as a separate window could do while this draft is open.
  const revised = { text: "नमूना: Pack the green cards 📦 after lunch.", excerpt: "green cards 📦" };
  await app.call("messages.edit", { id: first.id, text: revised.text }, workspace);
  await button(page, "Send").click();
  const rejection = page.getByText("Some quoted passages are no longer available.", { exact: true });
  const notice = page.getByRole("listitem").filter({ has: rejection });
  await expect(notice).toBeVisible();
  await notice.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(notice).toHaveCount(0);
  expect(
    (await list())
      .filter((m) => m.sender.kind === "owner")
      .map((m) => m.id)
      .sort(),
  ).toEqual([first.id, second.id].sort());
  await expect(draft(page)).toHaveValue(words);
  const rows = passages(page).getByRole("listitem");
  await expect(rows.nth(0).getByRole("status")).toHaveText("Original passage unavailable");
  await expect(rows.nth(1).locator("blockquote")).toHaveText(delivery.excerpt);
  await expect(commentFor(page, 1)).toHaveValue(keepComment);
  await expect(commentFor(page, 2)).toHaveValue(dropComment);

  await rows.nth(0).getByRole("button", { name: "Choose passage again", exact: true }).click();
  await selectPassage(page, revised);
  await expect(commentFor(page, 1)).toHaveValue(keepComment);
  await expect(passages(page).locator("blockquote")).toHaveText([revised.excerpt, delivery.excerpt]);
  await button(page, "Remove passage 2").click();
  await expect(rows).toHaveCount(1);
  await expect(draft(page)).toHaveValue(words);
  await expect(commentFor(page, 1)).toHaveValue(keepComment);

  await page.reload();
  await expect(draft(page)).toHaveValue(words);
  await expect(rows).toHaveCount(1);
  await expect(rows.locator("blockquote")).toHaveText(revised.excerpt);
  await expect(commentFor(page, 1)).toHaveValue(keepComment);
  await button(page, "Send").click();
  const reply = sentReply(page, words);
  await expect(reply.locator("blockquote")).toHaveText([revised.excerpt]);
  await expect(reply.getByText(keepComment, { exact: true })).toBeVisible();
  await expect(reply.getByText(dropComment, { exact: true })).toHaveCount(0);

  await app.call("messages.remove", { id: first.id }, workspace);
  await page.reload();
  await expect(message(page, first.id)).toHaveCount(0);
  await expect(reply.getByRole("status")).toHaveText("Original passage unavailable");
  await expect(reply.locator("blockquote")).toHaveCount(0);
  await expect(reply.getByRole("button", { name: "Go to original message", exact: true })).toHaveCount(0);
  await expect(reply.getByText(keepComment, { exact: true })).toBeVisible();
});

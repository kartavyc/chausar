import { DatabaseSync } from "node:sqlite";
import type { Locator } from "@playwright/test";
import type { Agent, Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

function seedHistory(app: Stage, chat: Conversation) {
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const insert = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,'agent',?,'complete',?,?,?)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    const start = Date.now() - 65_000;
    for (let i = 1; i <= 64; i++) {
      const id = "msg_" + crypto.randomUUID().replaceAll("-", "");
      const text = chat.title + " " + i + " · " + "Notes from the workshop. ".repeat(1 + (i % 5));
      const time = start + i * 1000;
      insert.run(id, chat.workspace_id, chat.id, chat.agent_ids[0]!, text, time, time);
      part.run(id, JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

// The virtual list also mounts rows outside the viewport. Measure the messages the owner can see.
function visibleMessages(log: Locator) {
  return log.evaluate((view) => {
    const frame = view.getBoundingClientRect();
    return Array.from(view.querySelectorAll("article[id]")).flatMap((row) => {
      const { top, bottom } = row.getBoundingClientRect();
      return bottom > frame.top && top < frame.bottom
        ? [{ id: row.id, top: Math.round(top - frame.top) }]
        : [];
    });
  });
}

test("two agents’ side tabs keep separate reading positions, unread replies and drafts", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Print workshop");
  const main = (await app.call("conversations.create", { title: "Print order" }, ws)) as Conversation;
  const createSide = async (name: string, title: string) => {
    const agent = (await app.call("agents.create", { name }, ws)) as Agent;
    const chat = (await app.call(
      "conversations.create",
      { kind: "side", parent_id: main.id, title, agent_ids: [agent.id] },
      ws,
    )) as Conversation;
    expect(chat.agent_ids).toEqual([agent.id]);
    seedHistory(app, chat);
    return chat;
  };
  const paper = await createSide("Mina", "Paper sizes");
  const ink = await createSide("Hari", "Ink colours");
  const unread = async (chat: Conversation) =>
    ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).unread;
  const counts = () => Promise.all([unread(paper), unread(ink)]);

  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/chat/" + main.id, ws);
  const mainDraft = page.getByRole("main").locator("textarea[data-message]");
  await mainDraft.fill("Check delivery dates");
  const sides = page.getByRole("navigation", { name: "Side chats" });
  const details = page.getByRole("complementary", { name: "Details" });
  const tab = (chat: Conversation) => details.getByRole("tab", { name: chat.title, exact: true });
  const draft = details.locator("textarea[data-message]");
  const log = details.getByRole("log", { name: "Conversation" });
  const latest = details.getByRole("button", { name: "Latest", exact: true });
  const paperReply = log
    .getByRole("article", { name: "Mina said" })
    .getByText("Use A4 paper.", { exact: true });
  const inkReply = log
    .getByRole("article", { name: "Hari said" })
    .getByText("Use navy ink.", { exact: true });
  const readEarlier = async (chat: Conversation, n: number, inset: number, note: string) => {
    await sides.getByRole("button", { name: chat.title, exact: true }).click();
    await expect(tab(chat)).toHaveAttribute("aria-selected", "true");
    await details.getByRole("button", { name: "Keep this tab" }).click();
    const line = (i: number) => chat.title + " " + i + " ·";
    await expect(log.getByText(line(64))).toBeInViewport();
    await expect.poll(() => unread(chat)).toBe(0);
    await draft.fill(note);
    await log.evaluate((view) => {
      view.scrollTop = 0;
    });
    // Wait for the previous page to be inserted above the original first message.
    await expect(
      log.locator("[data-index]:not([data-index='0'])").filter({ hasText: line(25) }),
    ).toBeInViewport();
    const anchor = log.locator("article").filter({ hasText: line(n) });
    await anchor.evaluate((row, inset) => {
      const view = row.closest('[role="log"]')!;
      view.scrollTop += row.getBoundingClientRect().top - view.getBoundingClientRect().top + inset;
    }, inset);
    await expect(latest).toBeVisible();
    const id = await anchor.getAttribute("id");
    await expect.poll(async () => (await visibleMessages(log))[0]).toEqual({ id, top: -inset });
    const saved = await visibleMessages(log);
    expect(saved.length).toBeGreaterThan(1);
    return async () => {
      await expect(tab(chat)).toHaveAttribute("aria-selected", "true");
      await expect(draft).toHaveValue(note);
      await expect(latest).toBeVisible();
      await expect.poll(() => visibleMessages(log)).toEqual(saved);
    };
  };

  const checkPaper = await readEarlier(paper, 22, 9, "Check the margins");
  const checkInk = await readEarlier(ink, 29, 21, "Ask about the blue");
  await expect.poll(counts).toEqual([0, 0]);

  app.ai.turns = [
    { when: "Confirm paper", steps: [() => ({ text: "Use A4 paper." })] },
    { when: "Confirm ink", steps: [() => ({ text: "Use navy ink." })] },
  ];
  await app.call("messages.send", { conversation_id: paper.id, text: "Confirm paper" }, ws);
  await app.call("messages.send", { conversation_id: ink.id, text: "Confirm ink" }, ws);
  await expect.poll(counts).toEqual([1, 1]);
  await checkInk();

  const switchTo = async (from: Conversation, to: Conversation, key: string) => {
    await tab(from).press(key);
    await expect(tab(to)).toBeFocused();
    await expect(tab(to)).toHaveAttribute("aria-selected", "true");
  };
  await switchTo(ink, paper, "ArrowLeft");
  await checkPaper();
  await expect(paperReply).not.toBeInViewport();
  await switchTo(paper, ink, "ArrowRight");
  await checkInk();
  await expect(inkReply).not.toBeInViewport();
  expect(await counts()).toEqual([1, 1]);

  const atEnd = async (reply: Locator) => {
    await expect(reply).toBeInViewport({ ratio: 1 });
    await expect
      .poll(() => log.evaluate((view) => Math.abs(view.scrollHeight - view.clientHeight - view.scrollTop)))
      .toBeLessThanOrEqual(1);
    await expect(latest).toBeHidden();
  };
  await latest.press("Enter");
  await expect(log).toBeFocused();
  await atEnd(inkReply);
  await expect.poll(counts).toEqual([1, 0]);
  await switchTo(ink, paper, "ArrowLeft");
  await checkPaper();
  expect(await counts()).toEqual([1, 0]);
  await latest.press("Enter");
  await expect(log).toBeFocused();
  await atEnd(paperReply);
  await expect.poll(counts).toEqual([0, 0]);
  await switchTo(paper, ink, "ArrowRight");
  await atEnd(inkReply);
  await expect(draft).toHaveValue("Ask about the blue");
  await switchTo(ink, paper, "ArrowLeft");
  await atEnd(paperReply);
  await expect(draft).toHaveValue("Check the margins");
  await expect(mainDraft).toHaveValue("Check delivery dates");
  expect(await app.call("messages.list", { conversation_id: main.id }, ws)).toEqual([]);
});

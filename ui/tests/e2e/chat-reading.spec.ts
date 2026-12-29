import { DatabaseSync } from "node:sqlite";
import type { Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

function seedReplies(app: Stage, ws: string, chat: string, start: number, end: number) {
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const insert = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at) VALUES (?,?,?,'chausar','complete',?,?,?)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES (?,0,?)");
    // The worker database can serve both tests. Keep a per-chat prefix
    // and an ascending suffix so equal timestamps still sort in seed order.
    const prefix = chat.slice(-24);
    for (let i = start; i <= end; i++) {
      const id = "msg_" + prefix + i.toString(16).padStart(8, "0");
      const text = "Milestone " + i + " • " + "Detailed notes for this item. ".repeat(1 + (i % 8));
      const time = Date.now() + i;
      insert.run(id, ws, chat, text, time, time);
      part.run(id, JSON.stringify({ type: "text", text }));
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

test("switching chats restores the exact reading position and leaves newer replies unread until Latest", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Reading desk");
  const chat = (await app.call("conversations.create", { title: "Research notes" }, ws)) as Conversation;
  const other = (await app.call("conversations.create", { title: "Budget notes" }, ws)) as Conversation;
  seedReplies(app, ws, chat.id, 1, 86);
  const unread = async () =>
    ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).unread;
  await app.open(page, "/chat/" + chat.id, ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const log = page.getByRole("log", { name: "Conversation" });
  await expect(log.getByText(/Milestone 86 •/)).toBeInViewport();
  await expect.poll(unread).toBe(0);
  await log.evaluate((e) => {
    e.scrollTop = 0;
  });
  // The first page starts with 47. Wait for the previous page to be
  // inserted and the list to anchor 47 before trying to move it again.
  const row = log.getByText(/Milestone 47 •/);
  await expect(
    log.locator("[data-index]:not([data-index='0'])").filter({ hasText: /Milestone 47 •/ }),
  ).toBeInViewport();
  await expect(row).toBeInViewport();
  // Leave the row partially visible across the top, not just anywhere in the overscan.
  const top = async () =>
    row.evaluate((e) => {
      const view = e.closest('[role="log"]');
      // The virtual list can recycle this element between lookup and measurement.
      if (!view || !e.isConnected) return Infinity;
      return Math.round(e.getBoundingClientRect().top - view.getBoundingClientRect().top);
    });
  await expect.poll(async () => log.evaluate((e) => e.scrollTop)).toBeGreaterThan(400);
  await row.evaluate((e) => {
    const view = e.closest('[role="log"]')!;
    view.scrollTop += e.getBoundingClientRect().top - view.getBoundingClientRect().top + 5;
  });
  await expect.poll(async () => Math.abs((await top()) + 5)).toBeLessThan(3);
  const saved = await top();
  expect(Number.isFinite(saved)).toBe(true);
  const switchTo = async (name: string) => page.getByRole("link", { name, exact: true }).click();
  await switchTo("Budget notes");
  await expect(page).toHaveURL(app.url + "/chat/" + other.id);
  await app.call("messages.send", { conversation_id: chat.id, text: "Please summarise milestones" }, ws);
  await expect.poll(unread).toBe(1);
  await switchTo("Research notes");
  await expect(row).toBeInViewport();
  await expect.poll(async () => Math.abs((await top()) - saved)).toBeLessThan(4);
  const latest = page.getByRole("button", { name: "Latest", exact: true });
  await expect(latest).toBeVisible();
  await expect(log.getByText("Here is a short answer.")).not.toBeInViewport();
  await expect.poll(unread).toBe(1);
  const viewport = (await log.boundingBox())!;
  expect((await latest.boundingBox())!.y).toBeGreaterThanOrEqual(viewport.y + viewport.height - 1);
  await latest.press("Enter");
  await expect(log).toBeFocused();
  await expect(log.getByText("Here is a short answer.")).toBeInViewport();
  await expect.poll(unread).toBe(0);
  await switchTo("Budget notes");
  await switchTo("Research notes");
  await expect(log.getByText("Here is a short answer.")).toBeInViewport();
  await expect(latest).toBeHidden();
});

test("a second window refreshes its chat list without posting the read position to the team", async ({
  app,
  page,
  context,
}) => {
  const ws = await app.workspace("Two windows");
  const chat = (await app.call("conversations.create", { title: "Daily notes" }, ws)) as Conversation;
  seedReplies(app, ws, chat.id, 1, 3);
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const unread = page.getByRole("link", { name: "Daily notes", exact: true });
  await expect(unread).toHaveClass(/font-semibold/);
  const other = await context.newPage();
  await other.goto(app.url + "/chat/" + chat.id);
  await expect(other.getByRole("log").getByText(/Milestone 3 •/)).toBeInViewport();
  await expect(unread).toHaveClass(/font-medium/);
  await other.close();
});

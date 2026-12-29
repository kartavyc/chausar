import { DatabaseSync } from "node:sqlite";
import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("the device setting updates another window, discussion order and keyboard navigation", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Ordering workshop");
  const other = await app.workspace("Other workshop");
  const create = async (title: string, space = ws) =>
    (await app.call("conversations.create", { title }, space)) as Conversation;
  const first = await create("First chat");
  const next = await create("Second chat");
  const foreign = await create("Other workshop chat", other);
  const agent = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
  const team = (await app.call(
    "conversations.create",
    {
      title: "Studio",
      agent_ids: [first.agent_ids[0], agent.id],
    },
    ws,
  )) as Conversation;
  const discuss = async (title: string) =>
    (await app.call("conversations.discuss", { title, channel_id: team.id }, ws)) as Conversation;
  const firstRoom = await discuss("Planning");
  const nextRoom = await discuss("Supplies");
  const pin = await discuss("Pinned notes");
  await app.call("conversations.update", { id: pin.id, pinned: true }, ws);
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN IMMEDIATE");
    const update = db.prepare("UPDATE conversations SET created_at=?, last_at=? WHERE id=?");
    for (const [i, chat] of [first, next, team, firstRoom, nextRoom, pin].entries()) {
      update.run(i + 1, i + 1, chat.id);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }

  await app.open(page, "/chat/" + first.id, ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const links = page.locator("#main [data-chat-link]");
  await expect(links).toHaveText([
    "Pinned notes",
    "Supplies",
    "Planning",
    "Studio",
    "Second chat",
    "First chat",
  ]);
  const settings = await page.context().newPage();
  await app.open(settings, "/settings/this-device", ws);
  const sort = settings.getByRole("combobox", { name: "Sort chats" });
  await expect(sort).toHaveText("Recent activity");
  await sort.focus();
  await settings.keyboard.press("Space");
  await settings.getByRole("option", { name: "Oldest created first" }).click();
  await expect(links).toHaveText([
    "Pinned notes",
    "First chat",
    "Second chat",
    "Studio",
    "Planning",
    "Supplies",
  ]);
  await settings.reload();
  await expect(sort).toHaveText("Oldest created first");
  await settings.close();
  await page.getByRole("link", { name: "First chat", exact: true }).focus();
  await page.keyboard.press("Alt+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(next.id + "$"));
  await expect(page.getByRole("link", { name: "Second chat", exact: true })).toBeFocused();

  await page.getByRole("link", { name: "Studio", exact: true }).click();
  await page.getByRole("button", { name: "Discussions", exact: true }).click();
  const rooms = page.getByRole("dialog").getByRole("list").getByRole("listitem");
  await expect(rooms).toHaveText([/Studio.*Main chat/, /Pinned notes/, /Planning/, /Supplies/]);
  await expect(rooms.nth(1).getByLabel("Pinned", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  await page
    .getByRole("region", { name: "Switch workspace" })
    .getByRole("button", { name: "Other workshop" })
    .click();
  await page.getByRole("link", { name: "Chat", exact: true }).click();
  await expect(links).toHaveText([foreign.title]);
});

test("an old unread chat moves ahead of a full page and loading more keeps stable unique rows", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paging workshop");
  const old = (await app.call("conversations.create", { title: "Old unread chat" }, ws)) as Conversation;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000; BEGIN");
    db.prepare("UPDATE conversations SET created_at=1, last_at=1 WHERE id=?").run(old.id);
    db.prepare(
      `INSERT INTO messages(id,workspace_id,conversation_id,sender,state,text,created_at,updated_at)
      VALUES (?, ?, ?, 'chausar', 'complete', 'A reminder', 1, 1)`,
    ).run("msg_order_fixture", ws, old.id);
    const insert =
      db.prepare(`INSERT INTO conversations(id,workspace_id,title,kind,state,pinned,last_at,origin,created_at,updated_at)
      SELECT ?,workspace_id,?,kind,state,0,?,origin,?,? FROM conversations WHERE id=?`);
    const assign = db.prepare(`INSERT INTO conversation_agents(conversation_id,agent_id,position)
      SELECT ?,agent_id,position FROM conversation_agents WHERE conversation_id=?`);
    for (let i = 2; i <= 202; i++) {
      const id = `cnv_order_fixture_${i}`;
      insert.run(id, `Filed chat ${i}`, i, i, i, old.id);
      assign.run(id, old.id);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await app.open(page, "/chat", ws);
  const links = page.locator("#main [data-chat-link]");
  await expect(links).toHaveCount(200);
  await expect(links.first()).toHaveText("Filed chat 202");
  await expect(page.getByRole("link", { name: old.title, exact: true })).toHaveCount(0);
  await page.goto(app.url + "/settings/this-device");
  await page.getByRole("combobox", { name: "Sort chats" }).click();
  await page.getByRole("option", { name: "Separate unread group" }).click();
  await page.goto(app.url + "/chat");
  await expect(links.first()).toHaveText(old.title);
  await expect(page.getByRole("heading", { name: "Unread", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Show more chats" }).click();
  await expect(links).toHaveCount(202);
  const targets = await links.evaluateAll((nodes) => nodes.map((node) => node.getAttribute("href")));
  expect(new Set(targets).size).toBe(202);
  await expect(links.last()).toHaveText("Filed chat 202");
  const unreadHeading = page.getByRole("heading", { name: "Unread", exact: true });
  await page.getByRole("link", { name: old.title, exact: true }).click();
  await expect
    .poll(async () => ((await app.call("conversations.get", { id: old.id }, ws)) as Conversation).unread)
    .toBe(0);
  await expect(unreadHeading).toBeVisible();
  await expect(links).toHaveCount(202);
  await expect(links.first()).toHaveText(old.title);
  await page.getByRole("link", { name: "Filed chat 2", exact: true }).click();
  await expect(unreadHeading).toHaveCount(0);
});

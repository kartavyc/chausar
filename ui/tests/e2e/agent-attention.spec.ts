import { DatabaseSync } from "node:sqlite";
import type { Agent, Conversation, MessageSent, Run, Tab } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Fictional print shop");
  const agent = (await app.call("agents.create", { name: "Mira" }, ws)) as Agent;
  const create = (title: string, parent_id?: string) =>
    app.call(
      "conversations.create",
      { title, parent_id, agent_ids: [agent.id] },
      ws,
    ) as Promise<Conversation>;
  const main = await create("Main notebook");
  const side = (title: string) => create(title, main.id);
  const send = async (chat: Conversation, text: string, state: Run["state"] = "done") => {
    const { run_id } = (await app.call(
      "messages.send",
      { conversation_id: chat.id, text },
      ws,
    )) as MessageSent;
    const run = () => app.call("runs.get", { id: run_id }, ws) as Promise<Run>;
    await expect.poll(async () => (await run()).state).toBe(state);
    return run();
  };
  const unread = async (chat: Conversation) =>
    ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).unread;
  function order(...oldestFirst: Conversation[]) {
    const db = new DatabaseSync(app.home + "/chausar.sqlite");
    try {
      db.exec("PRAGMA busy_timeout=5000");
      const update = db.prepare("UPDATE conversations SET last_at=? WHERE id=?");
      const base = Date.now() - 60_000;
      oldestFirst.forEach((chat, index) => update.run(base + index, chat.id));
    } finally {
      db.close();
    }
  }
  return { ws, agent, main, side, send, unread, order };
}

test("reselecting the visible agent despite another filter prefers an unseen question, then the newest unread reply and keeps both drafts", async ({
  page,
  app,
}) => {
  const { ws, main, side, send, unread, order } = await setup(app);
  await app.call("agents.create", { name: "Dev" }, ws);
  const question = await side("Paper colour");
  const older = await side("Old proof");
  const newer = await side("Recent proof");
  const visible = await side("Already beside the chat");
  await app.call("conversations.update", { id: older.id, pinned: true }, ws);
  await send(question, "Ask me which colour", "waiting");
  await send(visible, "Ask me which colour", "waiting");
  await send(older, "Read the first proof");
  await send(newer, "Read the next proof");
  order(question, older, newer, main, visible);
  await page.setViewportSize({ width: 1540, height: 920 });
  await app.open(page, `/chat/${main.id}?panel=conversation:${visible.id}`, ws);
  const primary = page.locator("[data-chat-main] textarea[data-message]");
  const beside = page.locator("[data-panel] textarea[data-message]");
  await expect(beside).toBeVisible();
  const aside = page.getByRole("complementary", { name: "Conversations", exact: true });
  const drawer = page.getByRole("dialog", { name: "Conversations", exact: true });
  if (!(await aside.isVisible()))
    await page.getByRole("main").getByRole("button", { name: "Conversations", exact: true }).click();
  const list = aside.or(drawer).filter({ visible: true });
  await expect(list).toBeVisible();
  await list.getByRole("button", { name: "Filter by agent", exact: true }).click();
  await page.getByRole("menuitemcheckbox", { name: "Dev", exact: true }).click();
  await expect(list.getByRole("button", { name: "Filtered by Dev" })).toBeVisible();
  if (await drawer.isVisible()) {
    await page.keyboard.press("Escape");
    await expect(drawer).toBeHidden();
  }
  await primary.fill("Unsent main draft");
  await beside.fill("Keep this only on the side");
  await expect.poll(() => unread(visible)).toBe(0);
  // Restore the unread marker after the pane has been seen. The sidebar must
  // exclude it even when it still heads the list of waiting conversations.
  await app.call("conversations.read", { id: visible.id, unread: true }, ws);
  const agent = page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: /^Mira/ });
  await agent.press("Enter");
  // A new conversation starts on its own. Back still follows the original
  // explicit panel address and restores the unrelated side draft.
  const expectChatOnly = async (id: string) => {
    await expect(page).toHaveURL(app.url + "/chat/" + id);
    await expect(page.locator("[data-panel]")).toHaveCount(0);
    await expect(beside).toHaveCount(0);
  };
  await expectChatOnly(question.id);
  // The transient status notice can repeat this text. Verify the actual message.
  await expect(
    page
      .locator("[data-chat-main]")
      .getByRole("article", { name: "Mira said" })
      .getByText("Which colour for the sweet boxes?", { exact: true }),
  ).toBeVisible();
  await expect(primary).toHaveValue("");
  await expect.poll(() => unread(question)).toBe(0);
  expect(await unread(older)).toBe(1);
  expect(await unread(newer)).toBe(1);
  expect(await unread(visible)).toBe(1);
  await page.goBack();
  await expect(primary).toHaveValue("Unsent main draft");
  await expect(beside).toHaveValue("Keep this only on the side");
  await agent.click();
  await expectChatOnly(newer.id);
  await expect.poll(() => unread(newer)).toBe(0);
  expect(await unread(older)).toBe(1);
});

test("the Hindi sidebar chooses an approval before a newer reply, while Latest chat keeps its meaning", async ({
  app,
  page,
}) => {
  const { ws, main, side, send, order, unread } = await setup(app);
  const pending = await side("Review permission");
  const reply = await side("Later reply");
  const run = await send(pending, "Please stop asking me about reminders", "waiting");
  expect(run.waiting[0]?.kind).toBe("approval");
  await send(reply, "Read another proof");
  order(pending, reply, main);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/chat/" + main.id, ws);
  const agent = page
    .getByRole("navigation", { name: "मुख्य" })
    .getByRole("button", { name: /^Mira.*आपकी ज़रूरत है/ });
  await agent.press("Space");
  await expect(page).toHaveURL(app.url + "/chat/" + pending.id);
  await expect.poll(() => unread(pending)).toBe(0);
  await agent.press("Shift+F10");
  await page.getByRole("menuitem", { name: "ताज़ा चैट" }).press("Enter");
  await expect(page).toHaveURL(app.url + "/chat/" + main.id);
  expect(await unread(reply)).toBe(1);
});

test("only the chat whose run handed off the requested browser tab gets priority", async ({ app, page }) => {
  const { ws, main, agent, side, send, order, unread } = await setup(app);
  const handoff = await side("Human check");
  const reply = await side("Another print");
  const tab = "tab_" + crypto.randomUUID().replaceAll("-", "");
  const profile = "bprof_" + crypto.randomUUID().replaceAll("-", "");
  // An inert tab record exercises the real ask operation without starting Chrome.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      "INSERT INTO browser_profiles(id,workspace_id,name,kind,agent_id,headless,created_at,updated_at) VALUES(?,?,'Test','agent',?,1,1,1)",
    ).run(profile, ws, agent.id);
    db.prepare(
      "INSERT INTO browser_tabs(id,workspace_id,profile_id,agent_id,url,title,state,created_at,updated_at) VALUES(?,?,?,?,'about:blank','Test','agent',1,1)",
    ).run(tab, ws, profile, agent.id);
  } finally {
    db.close();
  }
  const when = "Ask me to finish the check";
  app.ai.turns = [
    {
      when,
      steps: [() => ({ tool: { name: "browser.ask_person", input: { tab, reason: "Check the page" } } })],
    },
  ];
  await send(handoff, when);
  expect(((await app.call("browser.tabs", {}, ws)) as Tab[]).find((t) => t.id === tab)?.state).toBe("asked");
  await send(reply, "Read the next proof");
  order(handoff, reply, main);
  await app.open(page, "/chat/" + main.id, ws);
  await page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: /^Mira/ }).click();
  await expect(page).toHaveURL(app.url + "/chat/" + handoff.id);
  expect(await unread(reply)).toBe(1);
});

test("switching agents keeps the latest chat, then skips a removed membership and a timer", async ({
  page,
  app,
}) => {
  const { ws, main, side, send, order, unread } = await setup(app);
  const question = await side("Choose a cover");
  const removed = await side("Former assignment");
  const timer = await side("Timed reminder");
  await send(question, "Ask me which colour", "waiting");
  await send(removed, "Ask me which colour", "waiting");
  const other = (await app.call("agents.lead", {}, ws)) as Agent;
  await app.call("conversations.update", { id: removed.id, agent_ids: [other.id] }, ws);
  const when = "Check the proofs later";
  app.ai.turns = [
    {
      when,
      steps: [() => ({ tool: { name: "runs.wait", input: { minutes: 10, what: "Check the proofs" } } })],
    },
  ];
  const run = await send(timer, when, "waiting");
  expect(run.waiting[0]?.kind).toBe("time");
  order(question, timer, removed, main);
  await app.open(page, "/files", ws);
  const agent = page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: /^Mira/ });
  await agent.click();
  await expect(page).toHaveURL(app.url + "/chat/" + main.id);
  await agent.click();
  await expect(page).toHaveURL(app.url + "/chat/" + question.id);
  expect(await unread(removed)).toBe(1);
  expect(await unread(timer)).toBe(1);
});

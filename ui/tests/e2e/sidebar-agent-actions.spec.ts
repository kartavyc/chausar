import { DatabaseSync } from "node:sqlite";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const createAgent = (app: Stage, ws: string, name: string) =>
  app.call("agents.create", { name }, ws) as Promise<Agent>;
const createChat = (app: Stage, ws: string, agent: Agent, title: string) =>
  app.call("conversations.create", { agent_ids: [agent.id], title }, ws) as Promise<Conversation>;

function seedMessages(app: Stage, chat: Conversation, agent: Agent, afterReply = false) {
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const now = Date.now();
    const insert = db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,?,?,'complete',?,?,?)",
    );
    const part = db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)");
    const add = (sender: string, agentId: string | null, text: string, at: number) => {
      const id = "msg_" + crypto.randomUUID().replaceAll("-", "");
      insert.run(id, chat.workspace_id, chat.id, sender, agentId, text, at, at);
      part.run(id, JSON.stringify({ type: "text", text }));
    };
    add("agent", agent.id, "Proof checked", now);
    if (afterReply) add("owner", null, "Thank you", now + 1);
    db.prepare("UPDATE conversations SET last_at=? WHERE id=?").run(now + Number(afterReply), chat.id);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

test("the expanded and compact agent menus mark the reader's replies and share Pin", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Bindery desk");
  const agent = await createAgent(app, ws, "Nila");
  const other = await createAgent(app, ws, "Reva");
  const older = await createChat(app, ws, agent, "Earlier proofs");
  const latest = await createChat(app, ws, agent, "Current proofs");
  const unrelated = await createChat(app, ws, other, "Binding notes");
  seedMessages(app, older, agent);
  seedMessages(app, latest, agent, true);
  seedMessages(app, unrelated, other);
  const unread = async (chat: Conversation) =>
    ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).unread;

  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/chat/new", ws);
  const draft = page.locator("[data-chat-main] textarea[data-message]");
  await draft.fill("Review the spine lettering later");
  const nav = page.getByRole("navigation", { name: "Main" });
  const row = nav.getByRole("button", { name: "Nila", exact: true });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  await row.press("Shift+F10");
  await item("Mark as read").press("Enter");
  await expect
    .poll(async () => Promise.all([unread(older), unread(latest), unread(unrelated)]))
    .toEqual([0, 0, 1]);
  await expect(nav.getByRole("button", { name: "More for Nila", exact: true })).toBeFocused();

  await page.keyboard.press("ControlOrMeta+b");
  await expect(page.getByRole("separator", { name: "Sidebar width" })).toHaveCount(0);
  await row.press("Shift+F10");
  await item("Mark as unread").press("Enter");
  await expect
    .poll(async () => Promise.all([unread(older), unread(latest), unread(unrelated)]))
    .toEqual([0, 1, 1]);
  await row.press("Shift+F10");
  await item("Pin").press("ArrowRight");
  await item("Pin to top").press("Enter");
  await expect(row).toHaveCount(1);
  await page.keyboard.press("ControlOrMeta+b");
  await expect(
    nav
      .getByRole("group", { name: "Pinned", exact: true })
      .getByRole("button", { name: "Nila", exact: true }),
  ).toBeVisible();
  await expect(row).toHaveCount(1);
  await row.click({ button: "right" });
  await item("Pin").press("ArrowRight");
  await item("Unpin").press("Enter");
  await expect(nav.getByRole("group", { name: "Pinned", exact: true })).toHaveCount(0);
  await expect(draft).toHaveValue("Review the spine lettering later");
  await expect(page).toHaveURL(/\/chat\/new$/);
});

test("the Hindi compact menu creates an empty saved side chat and keeps both drafts", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Stationery workshop");
  const agent = await createAgent(app, ws, "Tara");
  const parent = await createChat(app, ws, agent, "मुख्य काम");
  await createChat(app, ws, agent, "बाद की चैट");
  seedMessages(app, parent, agent);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", sidebar: "rail" })),
  );
  await app.open(page, "/chat/" + parent.id, ws);
  const main = page.locator("[data-chat-main] textarea[data-message]");
  await main.fill("मुख्य चैट का मसौदा");
  await page.getByRole("button", { name: "Tara", exact: true }).press("Shift+F10");
  await page.getByRole("menuitem", { name: "नई अलग चैट", exact: true }).press("Enter");
  const form = page.getByRole("dialog", { name: "नई अलग चैट" });
  await expect(form.getByText("मुख्य काम", { exact: true })).toBeVisible();
  const name = form.getByRole("textbox");
  await expect(name).toBeFocused();
  await name.fill("कागज़ के नमूने");
  await name.press("Enter");
  const chats = () => app.call("conversations.list", { agent_id: agent.id }, ws) as Promise<Conversation[]>;
  await expect.poll(async () => (await chats()).filter((c) => c.kind === "side")).toHaveLength(1);
  const side = (await chats()).find((c) => c.kind === "side")!;
  expect(side).toMatchObject({ parent_id: parent.id, agent_ids: [agent.id], title: "कागज़ के नमूने" });
  expect(await app.call("messages.list", { conversation_id: side.id }, ws)).toEqual([]);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
  await expect.poll(() => new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + side.id);
  expect(new URL(page.url()).pathname).toBe("/chat/" + parent.id);
  const sideDraft = page.getByRole("complementary").locator("textarea[data-message]");
  await sideDraft.fill("अलग चैट का मसौदा");
  await page.reload();
  await expect(main).toHaveValue("मुख्य चैट का मसौदा");
  await expect(sideDraft).toHaveValue("अलग चैट का मसौदा");
});

test("a side chat waits for its parent to be restored and keeps the name for retry", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Book proofs");
  const agent = await createAgent(app, ws, "Amal");
  const parent = await createChat(app, ws, agent, "Proof notes");
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "More for Amal", exact: true }).click();
  await page.getByRole("menuitem", { name: "New side chat", exact: true }).click();
  const form = page.getByRole("dialog", { name: "New side chat" });
  const name = form.getByRole("textbox", { name: "Name" });
  await name.fill("A second proof");
  await app.call("conversations.archive", { id: parent.id }, ws);
  await name.press("Enter");
  await expect(form.getByText("This chat is unavailable here. Check the active workspace.")).toBeVisible();
  await expect(name).toHaveValue("A second proof");
  const chats = () => app.call("conversations.list", { agent_id: agent.id, include_archived: true }, ws);
  expect(await chats()).toMatchObject([{ id: parent.id, state: "archived" }]);
  await app.call("conversations.restore", { id: parent.id }, ws);
  await name.press("Enter");
  await expect(form).toHaveCount(0);
  await expect
    .poll(chats)
    .toEqual(
      expect.arrayContaining([
        expect.objectContaining({ kind: "side", parent_id: parent.id, title: "A second proof" }),
      ]),
    );
});

test("a paired member loses the side chat action and open form when agent access changes", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Small print room");
  const agent = await createAgent(app, ws, "Meera");
  const parent = await createChat(app, ws, agent, "Proof notes");
  const pair = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pair.code, name: "Proofreader's tablet" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  const grant = (agents: Record<string, "view" | "chat">) =>
    app.call("devices.set_agents", { id: ok.device_id, workspace_id: ws, agents }, ws);
  await grant({ [agent.id]: "chat" });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id), [
    new URL(app.url).host,
    ws,
  ] as const);
  await page.goto(app.url + "/#token=" + ok.token);
  const row = page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "Meera", exact: true });
  await row.press("Shift+F10");
  const side = page.getByRole("menuitem", { name: "New side chat", exact: true });
  await side.press("Enter");
  const form = page.getByRole("dialog", { name: "New side chat" });
  await form.getByRole("textbox").fill("Pending notes");
  await grant({ [agent.id]: "view" });
  await expect(form).toHaveCount(0);
  await row.press("Shift+F10");
  await expect(side).toHaveCount(0);
  await page.keyboard.press("Escape");
  await grant({});
  await expect(row).toHaveCount(0);
  expect(await app.call("conversations.list", { agent_id: agent.id }, ws)).toMatchObject([{ id: parent.id }]);
});

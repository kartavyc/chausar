import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, ConversationContext } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Ideas desk");
  const agent = (await app.call("agents.create", { name: "Rhea" }, ws)) as Agent;
  const single = (await app.call(
    "conversations.create",
    { title: "Campaign checklist", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const shared = (await app.call(
    "conversations.create",
    { title: "Team budget", agent_ids: [agent.id, ((await app.call("agents.lead", {}, ws)) as Agent).id] },
    ws,
  )) as Conversation;
  await app.call("conversations.archive", { id: shared.id }, ws);
  await app.call("conversations.create", { title: "Other chat" }, ws);
  const note = (sender: "owner" | "agent" = "agent", text = "Unshared reply extract") => {
    const id = "msg_" + crypto.randomUUID().replaceAll("-", "");
    const db = new DatabaseSync(app.home + "/chausar.sqlite");
    try {
      db.exec("PRAGMA busy_timeout=5000;BEGIN");
      const now = Date.now();
      db.prepare(
        "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,?,?,'complete',?,?,?)",
      ).run(id, ws, single.id, sender, sender === "agent" ? agent.id : null, text, now, now);
      db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)").run(
        id,
        JSON.stringify({ type: "text", text }),
      );
      db.prepare("UPDATE conversations SET last_at=? WHERE id=?").run(now, single.id);
      db.exec("COMMIT");
    } finally {
      db.close();
    }
    return id;
  };
  const first = note();
  return {
    ws,
    agent,
    single,
    note,
    first,
    get: () => app.call("agents.get", { id: agent.id }, ws) as Promise<Agent>,
  };
}

async function paired(app: Stage, page: Page, ws: string, role: string) {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as { code: string };
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.getByRole("link", { name: "Settings", exact: true })).toBeVisible();
  await page.goto(app.url + "/agents");
}

test("agent keyboard menu narrows history to its own chats, opens usage and returns focus", async ({
  page,
  app,
}, info) => {
  const { ws, agent, get, single } = await setup(app);
  await app.open(page, "/agents", ws);
  const link = page.getByRole("link", { name: "Rhea", exact: true });
  await link.press("Shift+F10");
  const history = page.getByRole("menuitem", { name: "Chat history" });
  await expect(history).toBeVisible();
  await expect.poll(async () => (await history.boundingBox())?.x ?? 0).toBeGreaterThan(300);
  await page.screenshot({ path: info.outputPath("menu.png") });
  await history.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Chat history", exact: true });
  await expect(dialog.getByText("Campaign checklist")).toBeVisible();
  await expect(dialog.getByText("Team budget")).toBeVisible();
  await expect(dialog.getByText("Archived")).toBeVisible();
  await expect(dialog).not.toContainText(/Unshared reply extract|Other chat/);
  expect((await get()).unread).toBe(1);
  await dialog.getByPlaceholder("Search chat titles").fill("Campaign");
  await expect(dialog.getByText("Team budget")).toHaveCount(0);
  await dialog.getByRole("button", { name: "History and AI usage for Campaign checklist" }).click();
  await expect(page.getByRole("dialog", { name: "Chat history and AI usage" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Mark as read" }).click();
  await expect(dialog.getByRole("button", { name: "Mark as unread" })).toBeVisible();
  await expect.poll(async () => (await get()).unread).toBe(0);
  await dialog.getByRole("button", { name: "Mark as unread" }).click();
  await expect.poll(async () => (await get()).unread).toBe(1);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Arrange Rhea" })).toBeFocused();
  await link.click();
  await expect(page).toHaveURL(new RegExp("/agents/" + agent.id));
  await page.getByRole("button", { name: "More", exact: true }).last().click();
  await history.click();
  await dialog.getByRole("link", { name: /Campaign checklist/ }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + single.id));
});

test("agent history shows a saved summary, queues compaction, and opens the learning review", async ({
  app,
  page,
}) => {
  const { ws, agent, single, first, note } = await setup(app);
  // A stateless connection needs a completed exchange beyond the saved summary.
  note("owner", "List the launch tasks.");
  note("agent", "Review the audience, timing and budget.");
  note("owner", "Keep the budget in a separate section.");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare(
      "UPDATE conversations SET summary=?, summary_upto=(SELECT seq FROM messages WHERE id=?) WHERE id=?",
    ).run("The sample campaign needs a checklist.", first, single.id);
    db.prepare(
      "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at) VALUES(?,?,?,NULL,0,'{}',?)",
    ).run(single.id, agent.id, "openai", Date.now());
  } finally {
    db.close();
  }
  await app.open(page, "/agents", ws);
  await page.getByRole("link", { name: "Rhea", exact: true }).press("Shift+F10");
  await page.getByRole("menuitem", { name: "Chat history" }).click();
  const history = page.getByRole("dialog", { name: "Chat history", exact: true });
  const search = history.getByRole("searchbox", { name: "Search chat titles" });
  await search.fill("Checklist");
  await history.getByRole("button", { name: "History and AI usage for Campaign checklist" }).click();
  const usage = page.getByRole("dialog", { name: "Chat history and AI usage" });
  await usage.getByText("AI summary of earlier messages", { exact: true }).click();
  await expect(usage.getByText("The sample campaign needs a checklist.")).toBeVisible();
  await usage.getByRole("button", { name: "Shorten history before the next reply" }).click();
  await expect(usage.getByText("Request queued. Your messages stay here.")).toBeVisible();
  const context = (await app.call("conversations.context", { id: single.id }, ws)) as ConversationContext;
  expect(context.agents[0]?.compact_next).toBe(true);
  await usage.getByRole("button", { name: "Review for learning" }).click();
  const review = page.getByRole("dialog", { name: "Review for learning" });
  await expect(review.getByText("No new replies to review.")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(usage).toBeVisible();
  await usage.getByRole("button", { name: "Back to chat history" }).click();
  await expect(search).toHaveValue("Checklist");
  await expect(history.getByText("Team budget")).toHaveCount(0);
  expect(await app.call("messages.get", { id: first }, ws)).toMatchObject({ id: first });
});

test("right click changes a group, copies only the ID, duplicates and archives without deleting the original", async ({
  page,
  app,
}) => {
  const { ws, agent, get } = await setup(app);
  await page.addInitScript(() =>
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (value: string) => {
          document.documentElement.dataset.copied = value;
        },
      },
    }),
  );
  await app.open(page, "/agents", ws);
  const edit = () => page.getByRole("link", { name: "Rhea", exact: true }).click({ button: "right" });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  await edit();
  await item("Move to group").click();
  const dialog = page.getByRole("dialog", { name: "Move to group" });
  await dialog.getByLabel("Group", { exact: true }).fill("Launch");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("heading", { name: "Launch" })).toBeVisible();
  expect((await get()).folder).toBe("Launch");
  await edit();
  await item("Manage agent").hover();
  await item("Copy agent ID").click();
  await expect(page.locator("html")).toHaveAttribute("data-copied", agent.id);
  await edit();
  await item("Manage agent").hover();
  await item("Make a copy").click();
  await page.getByRole("dialog").getByRole("button", { name: "Create copy" }).click();
  await expect(page.getByRole("heading", { name: "Rhea copy" })).toBeVisible();
  await page.goBack();
  await edit();
  await item("Manage agent").hover();
  await item("Archive").click();
  await expect.poll(async () => (await get()).state).toBe("archived");
  await page.getByRole("button", { name: "1 archived agent" }).click();
  await edit();
  await item("Manage agent").hover();
  await expect(item("Make a copy")).toHaveCount(0);
  await item("Bring back").click();
  await expect.poll(async () => (await get()).state).toBe("active");
});

test("a member’s read marker never clears a later reply or another person’s count", async ({ page, app }) => {
  const { ws, get, note, first } = await setup(app);
  let agentRead: string | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (req.op === "conversations.read" && !agentRead) {
        agentRead = req.input.message_id;
        note();
      }
      server.send(raw);
    });
  });
  await paired(app, page, ws, "member");
  await page.getByRole("link", { name: "Rhea", exact: true }).press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Notifications" })).toHaveCount(0);
  await page.getByRole("menuitem", { name: "Chat history" }).click();
  const dialog = page.getByRole("dialog", { name: "Chat history" });
  await dialog.getByRole("button", { name: "Mark as read" }).click();
  await expect.poll(() => agentRead).toBe(first);
  await expect.poll(async () => (await get()).unread).toBe(2);
  await expect(dialog.getByLabel("1 unread")).toBeVisible();
});

test("a viewer can resume chat history but cannot arrange, archive, send or duplicate an agent", async ({
  page,
  app,
}) => {
  const { ws } = await setup(app);
  await paired(app, page, ws, "viewer");
  const agent = page.getByRole("link", { name: "Rhea", exact: true });
  await agent.press("Shift+F10");
  await expect(page.getByRole("menuitem", { name: "Chat history" })).toBeVisible();
  await expect(
    page.getByRole("menuitem", { name: /New chat|Edit details|Move to group|Keep at the top|Archive|Pause/ }),
  ).toHaveCount(0);
  const manage = page.getByRole("menuitem", { name: "Manage agent" });
  if (await manage.isVisible()) {
    await manage.hover();
    await expect(page.getByRole("menuitem", { name: /Make a copy|Archive|Delete/ })).toHaveCount(0);
  }
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await agent.click();
  await expect(page.getByRole("button", { name: "Message", exact: true })).toHaveCount(0);
});

test("Hindi history fits a narrow screen and new chats keep drafts with their recipients", async ({
  page,
  app,
}, info) => {
  const { ws, agent } = await setup(app);
  await page.setViewportSize({ width: 375, height: 812 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("अभी नहीं भेजना");
  await app.open(page, "/agents", ws);
  const open = () => page.getByRole("link", { name: "Rhea", exact: true }).press("Shift+F10");
  await open();
  await page.getByRole("menuitem", { name: "पिछली चैट" }).click();
  const dialog = page.getByRole("dialog", { name: "पिछली चैट" });
  await expect(dialog.getByText("Campaign checklist")).toBeVisible();
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  await dialog.getByRole("button", { name: "Campaign checklist का इतिहास और एआई इस्तेमाल" }).click();
  const usage = page.getByRole("dialog", { name: "बातचीत का इतिहास और एआई का इस्तेमाल" });
  await usage.getByRole("button", { name: "चैट हटाएँ", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: "यह बातचीत हटाएँ?" });
  await expect(confirm).toContainText("Campaign checklist");
  await expect(confirm.getByRole("button", { name: "रद्द करें", exact: true })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(usage).toBeVisible();
  await usage.getByRole("button", { name: "चैट हटाएँ", exact: true }).click();
  await confirm.getByRole("button", { name: "चैट हटाएँ", exact: true }).click();
  await expect(dialog.getByText("Campaign checklist")).toHaveCount(0);
  await expect(dialog.getByText("Team budget")).toBeVisible();
  await expect.poll(() => app.call("conversations.list", { agent_id: agent.id }, ws)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Rhea के विकल्प" })).toBeFocused();
  await open();
  await page.getByRole("menuitem", { name: "नई चैट" }).click();
  await expect(page).toHaveURL(new RegExp("with=" + agent.id));
  await expect(box).toHaveValue("");
  await box.fill("रिया का मसौदा");
  await page.goto(app.url + "/chat/new");
  await expect(box).toHaveValue("अभी नहीं भेजना");
  await page.goto(app.url + "/chat/new?with=" + agent.id);
  await expect(box).toHaveValue("रिया का मसौदा");
});

test("the sidebar marks an inactive chat without navigating or clearing a draft", async ({ app, page }) => {
  const { ws, get } = await setup(app);
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("Keep this question for later.");
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const link = page.getByRole("link", { name: /Campaign checklist/ }).first();
  await link.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark as read" }).click();
  await expect.poll(async () => (await get()).unread).toBe(0);
  await link.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Mark as unread" }).click();
  await expect.poll(async () => (await get()).unread).toBe(1);
  await expect(box).toHaveValue("Keep this question for later.");
  expect(new URL(page.url()).pathname).toBe("/chat/new");
});

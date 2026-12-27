import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, Me, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function openHistory(page: Page, name: string) {
  await page.getByRole("link", { name, exact: true }).press("Shift+F10");
  await page.getByRole("menuitem", { name: "Chat history" }).click();
  return page.getByRole("dialog", { name: "Chat history", exact: true });
}

async function viewer(app: Stage, workspace: string, agent: Agent) {
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [workspace],
  })) as Pairing;
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  const call = caller(app.url, ok.token);
  const { device_id } = (await call("people.me", {}, workspace)) as Me;
  await app.call("devices.set_agents", {
    id: device_id,
    workspace_id: workspace,
    agents: { [agent.id]: "view" },
  });
  return { token: ok.token, call };
}

// Seed the volume case in a single transaction in the worker's throwaway home.
function newerChats(app: Stage, workspace: string, open: string, hidden: string, imported: string) {
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    const insert = db.prepare(
      `INSERT INTO conversations(id,workspace_id,title,kind,state,pinned,last_at,origin,created_at,updated_at)
       VALUES(?,?,?,?,'open',?,?,'manual',?,?)`,
    );
    const seat = db.prepare("INSERT INTO conversation_agents VALUES(?,?,?)");
    const now = Date.now();
    db.prepare("UPDATE conversations SET last_at=? WHERE id=?").run(now - 10, imported);
    for (let i = 0; i < 1036; i++) {
      const id = "cnv_" + randomUUID().replaceAll("-", "");
      const restricted = i >= 1005;
      const title = restricted ? "Restricted archive brief" : `Recent brief ${i}`;
      insert.run(
        id,
        workspace,
        title,
        restricted ? "group" : "direct",
        Number(i === 0 || restricted),
        now,
        now,
        now,
      );
      seat.run(id, open, 0);
      if (restricted) seat.run(id, hidden, 1);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

test("agent history pages past hidden chats and searches imports behind over a thousand newer chats", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Sample archive");
  const elsewhere = await app.workspace("Other sample archive");
  const agent = async (name: string, at = workspace) =>
    (await app.call("agents.create", { name }, at)) as Agent;
  const open = await agent("Rhea");
  const hidden = await agent("Mira");
  const foreign = await agent("Asha", elsewhere);
  const imported = (await app.call(
    "conversations.import",
    {
      title: "Archive brief पुरानी योजना",
      source: "chatgpt",
      agent_ids: [open.id],
      turns: [{ speaker: "human", text: "A sample plan to retain." }],
    },
    workspace,
  )) as Conversation;
  await app.call("conversations.archive", { id: imported.id }, workspace);
  const priorParticipant = (await app.call(
    "conversations.create",
    { title: "Former team archive brief", agent_ids: [open.id, hidden.id] },
    workspace,
  )) as Conversation;
  await app.call("conversations.update", { id: priorParticipant.id, agent_ids: [open.id] }, workspace);
  await app.call(
    "conversations.create",
    { title: "Foreign archive brief", agent_ids: [foreign.id] },
    elsewhere,
  );
  newerChats(app, workspace, open.id, hidden.id, imported.id);
  const { token, call } = await viewer(app, workspace, open);
  await page.addInitScript(([host, ws]) => sessionStorage.setItem("chausar.window-workspace." + host, ws), [
    new URL(app.url).host,
    workspace,
  ] as const);
  await page.goto(app.url + "/#token=" + token);
  await expect(page.getByRole("navigation", { name: "Main" })).toBeVisible();
  await page.goto(app.url + "/agents");
  const history = await openHistory(page, open.name);
  const links = history.getByRole("link");
  await expect(links).toHaveCount(20);
  await expect(links.first()).toContainText("Recent brief 0");
  await history.getByRole("button", { name: "Show more chats" }).click();
  await expect(links).toHaveCount(40);
  expect(
    new Set(await links.evaluateAll((nodes) => nodes.map((node) => node.getAttribute("href")))).size,
  ).toBe(40);
  const search = history.getByRole("searchbox", { name: "Search chat titles" });
  await search.fill("ARCHIVE BRIEF");
  await expect(links).toHaveCount(1);
  await expect(links.first()).toContainText("Archive brief पुरानी योजना");
  await expect(links.first()).toContainText("Archived");
  await search.fill("पुरानी");
  await expect(links.first()).toContainText("Archive brief पुरानी योजना");
  const browse = { agent_id: open.id, include_archived: true, limit: 500 };
  const firstPage = (await call(
    "conversations.list",
    { ...browse, history: {} },
    workspace,
  )) as Conversation[];
  const nextPage = async (last: Conversation) => {
    const { id, pinned, last_at } = last;
    return (await call(
      "conversations.list",
      { ...browse, history: { before: { id, pinned, last_at } } },
      workspace,
    )) as Conversation[];
  };
  expect(firstPage).toHaveLength(500);
  const secondPage = await nextPage(firstPage.at(-1)!);
  expect(secondPage).toHaveLength(500);
  const lastPage = await nextPage(secondPage.at(-1)!);
  const browsed = [...firstPage, ...secondPage, ...lastPage];
  expect(new Set(browsed.map((chat) => chat.id)).size).toBe(1006);
  expect(browsed.at(-1)?.id).toBe(imported.id);
  const input = { agent_id: open.id, history: { title: "archive brief" }, include_archived: true, limit: 1 };
  expect(await call("conversations.list", input, workspace)).toMatchObject([{ id: imported.id }]);
  await expect(call("conversations.list", input, elsewhere)).rejects.toThrow(/not in this workspace/);
  await expect(call("conversations.remove", { id: imported.id }, workspace)).rejects.toThrow();
  await links.first().click();
  await expect(page).toHaveURL(new RegExp("/chat/" + imported.id));
  await expect(page.getByText("A sample plan to retain.")).toBeVisible();
});

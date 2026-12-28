import type { Page } from "@playwright/test";
import type { Agent, Conversation, Me, Message, MessageSent, Pairing, Task } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const createChat = (app: Stage, ws: string, title: string, agent: Agent, parent?: Conversation) =>
  app.call(
    "conversations.create",
    parent
      ? { title, agent_ids: [agent.id], kind: "side", parent_id: parent.id }
      : { title, agent_ids: [agent.id] },
    ws,
  ) as Promise<Conversation>;

test("Work searches tasks and side chats together and opens each in its own context", async ({
  app,
  page,
}) => {
  await page.setViewportSize({ width: 1320, height: 900 });
  const ws = await app.workspace("Print samples");
  const a = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
  const b = (await app.call("agents.create", { name: "Milo" }, ws)) as Agent;
  const main = await createChat(app, ws, "Print orders", b);
  const side = await createChat(app, ws, "Indigo labels", b, main);
  const second = await createChat(app, ws, "Paper weights", a, main);
  const archived = await createChat(app, ws, "Old finish samples", b, main);
  await app.call("conversations.archive", { id: archived.id }, ws);
  const prior = (await app.call("tasks.create", { title: "Agree the swatch" }, ws)) as Task;
  const task = (await app.call(
    "tasks.create",
    { title: "Indigo delivery checklist", agent_id: a.id, depends_on: [prior.id] },
    ws,
  )) as Task;

  await app.open(page, "/work", ws);
  const search = page.getByRole("searchbox", { name: "Search tasks, side chats or agents" });
  const status = page.getByRole("combobox", { name: "Work filter" });
  const sides = page.getByRole("region", { name: "Side chats" });
  const label = sides.getByRole("link", { name: side.title });
  const taskRow = page.getByRole("button", { name: task.title });
  const choose = async (control: typeof status, name: string) => {
    await control.click();
    await page.getByRole("option", { name, exact: true }).click();
  };

  await expect(sides.getByRole("link", { name: second.title })).toBeVisible();
  await expect(sides.getByRole("link", { name: archived.title })).toHaveCount(0);
  await search.fill("indigo");
  await expect(label).toBeVisible();
  await expect(taskRow).toBeVisible();
  await expect(sides.getByRole("link", { name: second.title })).toHaveCount(0);
  await taskRow.click();
  const details = page.getByRole("complementary", { name: "Details" });
  await expect(details.getByRole("heading", { name: task.title, exact: true })).toBeVisible();
  await details.getByRole("button", { name: "Close panel" }).click();

  const whose = page.getByRole("combobox", { name: "Whose work" });
  await choose(whose, b.name);
  await expect(label).toBeVisible();
  await expect(taskRow).toHaveCount(0);
  await choose(whose, "Everyone");
  await choose(status, "Archived side chats");
  await search.fill("");
  await expect(sides.getByRole("link", { name: archived.title })).toBeVisible();
  await expect(label).toHaveCount(0);
  await choose(status, "Paused side chats");
  await expect(sides.getByText("No matching side chats")).toBeVisible();
  await app.call("conversations.pause", { id: side.id }, ws);
  await expect(label).toBeVisible();
  await expect(sides.getByText("Paused", { exact: true }).filter({ visible: true })).toBeVisible();
  await expect(label).toHaveAttribute("href", `/chat/${main.id}?panel=conversation:${side.id}`);
  await label.press("Enter");
  await expect.poll(() => new URL(page.url()).searchParams.get("panel")).toBe(`conversation:${side.id}`);
  await expect(page.getByRole("heading", { name: main.title })).toBeVisible();
  await expect(details).toContainText(side.title);
});

async function pair(app: Stage, page: Page, ws: string, role: "member" | "viewer") {
  const { code } = (await app.call("devices.pair_start", { role, workspaces: [ws] })) as Pairing;
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: `Sample ${role}` }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, workspace]) => sessionStorage.setItem("chausar.window-workspace." + host, workspace),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  return caller(app.url, ok.token);
}

test("paired readers only find side chats they can read, including after agent access is revoked", async ({
  fresh: app,
  browser,
}) => {
  const ws = await app.workspace("Sample studio");
  const otherWs = await app.workspace("Sample archive");
  const a = (await app.call("agents.create", { name: "Nila" }, ws)) as Agent;
  const b = (await app.call("agents.create", { name: "Milo" }, ws)) as Agent;
  const main = await createChat(app, ws, "Sample orders", a);
  const other = await createChat(app, ws, "Sample stock", b);
  const shared = await createChat(app, ws, "Sample labels", a, main);
  const restricted = await createChat(app, ws, "Sample stock count", b, other);
  const otherAgent = (await app.call("agents.create", { name: "Omi" }, otherWs)) as Agent;
  const foreign = await createChat(app, otherWs, "Foreign orders", otherAgent);
  await createChat(app, otherWs, "Other workspace labels", otherAgent, foreign);

  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const sent = (await app.call(
    "messages.send",
    { conversation_id: main.id, text: "Confirm the sample order" },
    ws,
  )) as MessageSent;
  const messages = (await app.call("messages.list", { conversation_id: main.id }, ws)) as Message[];
  const source = messages.find((message) => message.id === sent.message_id)!;
  const branch = {
    id: main.id,
    message_id: source.id,
    expected_updated_at: source.updated_at,
    agent_id: a.id,
  };
  await app.call("conversations.open_message_side", { ...branch, title: "Owner sample notes" }, ws);

  const member = await browser.newPage({ viewport: { width: 1320, height: 900 } });
  const viewer = await browser.newPage({ viewport: { width: 1320, height: 900 } });
  try {
    const call = await pair(app, member, ws, "member");
    const me = (await call("people.me", {}, ws)) as Me;
    await call("conversations.open_message_side", { ...branch, title: "My sample notes" }, ws);
    await member.goto(app.url + "/work");
    const memberSides = member.getByRole("region", { name: "Side chats" });
    const memberLink = memberSides.getByRole("link", { name: "My sample notes" });
    await expect(memberLink).toBeVisible();
    await expect(memberSides.getByRole("link", { name: restricted.title })).toBeVisible();
    await expect(memberSides).not.toContainText(/Owner sample notes|Other workspace labels/);
    await memberLink.click();
    await expect(member.getByRole("link", { name: "Go to the original message" })).toHaveAttribute(
      "href",
      `/chat/${main.id}?message=${source.id}`,
    );
    await member.goto(app.url + "/work");
    await expect(memberLink).toBeVisible();
    await app.call("devices.set_agents", { id: me.device_id, workspace_id: ws, agents: { [a.id]: "chat" } });
    await expect(memberSides.getByRole("link", { name: restricted.title })).toHaveCount(0);
    await expect(memberLink).toBeVisible();
    await expect(memberSides.getByRole("link", { name: restricted.title })).toHaveCount(0);

    await viewer.addInitScript(() =>
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
    );
    await pair(app, viewer, ws, "viewer");
    await viewer.goto(app.url + "/work");
    const search = viewer.getByRole("searchbox", { name: "काम, अलग चैट या एजेंट खोजें" });
    await search.fill("sample");
    const viewerSides = viewer.getByRole("region", { name: "अलग चैट" });
    await expect(viewerSides).not.toContainText(/Owner sample notes|My sample notes|Other workspace labels/);
    await expect(viewer.getByRole("button", { name: "नया काम", exact: true })).toHaveCount(0);
    await viewerSides.getByRole("link", { name: shared.title }).click();
    await expect
      .poll(() => new URL(viewer.url()).searchParams.get("panel"))
      .toBe(`conversation:${shared.id}`);
    await expect(viewer.getByRole("complementary", { name: "विवरण" })).toContainText(shared.title);
    await expect(viewer.locator("textarea[data-message]")).toHaveCount(0);
  } finally {
    await member.close();
    await viewer.close();
  }
});

import { createServer } from "node:http";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, MessageSend, RecentTabUse, Tab } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const site = createServer((request, response) => {
  const label = request.url === "/packing" ? "Carton count 37" : "Ink batch 82";
  response.setHeader("content-type", "text/html; charset=utf-8");
  response.end(`<!doctype html><title>Workshop records</title><h1>${label}</h1>`);
});
let origin: string;
test.beforeAll(async () => {
  origin = "http://127.0.0.1:" + (await listenLocal(site, 0));
});
test.afterAll(() => closeLocal(site));
test.use({ viewport: { width: 1440, height: 900 } });

function desk(app: Stage, page: Page, ws: string) {
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const panel = page.getByRole("complementary", { name: "Details" });
  const picker = page.getByRole("dialog", { name: "Browse beside chat" });
  const send = (conversation_id: string, text: string, extra: Partial<MessageSend> = {}) =>
    app.call("messages.send", { conversation_id, text, ...extra }, ws);
  const history = async (conversation_id: string) =>
    JSON.stringify(await app.call("messages.list", { conversation_id }, ws));
  const tabs = () => app.call("browser.tabs", {}, ws) as Promise<Tab[]>;
  const recent = (conversation_id: string) =>
    app.call("browser.recent_use", { conversation_id }, ws) as Promise<RecentTabUse[]>;
  async function createSide(parent: Conversation, title: string, menu = "More for this conversation") {
    await button(menu).click();
    await page.getByRole("menuitem", { name: "New side chat", exact: true }).click();
    const form = page.getByRole("dialog", { name: "New side chat" });
    await form.getByRole("textbox", { name: "Name" }).fill(title);
    await form.getByRole("button", { name: "Open side chat" }).click();
    await expect(panel.locator("textarea[data-message]")).toBeVisible();
    const chats = (await app.call("conversations.list", {}, ws)) as Conversation[];
    const side = chats.find((c) => c.title === title);
    expect(side).toMatchObject({ kind: "side", parent_id: parent.id, agent_ids: parent.agent_ids });
    await expect.poll(() => new URL(page.url()).searchParams.get("panel")).toBe("conversation:" + side!.id);
    return side!.id;
  }
  async function writeBeside(text: string) {
    await panel.locator("textarea[data-message]").fill(text);
    await panel.getByRole("button", { name: "Send", exact: true }).click();
  }
  return { button, panel, picker, send, history, tabs, recent, createSide, writeBeside };
}

const openPage = (path: string) => () => ({
  tool: { name: "browser.open", input: { url: origin + path, keep: true } },
});
const snapshot = (tab: string) => () => ({ tool: { name: "browser.snapshot", input: { tab } } });

test("a tab opened in a new side chat shows activity there and is readable in main and a sibling created from the sidebar", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Packing room");
  const agent = (await app.call(
    "agents.create",
    { name: "Leela", provider_id: "openai", autonomy: "autonomous" },
    ws,
  )) as Agent;
  const main = (await app.call(
    "conversations.create",
    { title: "Dispatch", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const { button, panel, picker, send, history, tabs, recent, createSide, writeBeside } = desk(app, page, ws);
  const release = Promise.withResolvers<void>();
  let holding = false;
  app.ai.turns = [
    {
      when: "Open the packing sheet",
      steps: [
        openPage("/packing"),
        async () => {
          holding = true;
          await release.promise;
          return { text: "Sheet opened." };
        },
      ],
    },
  ];
  await app.open(page, "/chat/" + main.id, ws);
  const first = await createSide(main, "Count the cartons");
  try {
    await writeBeside("Open the packing sheet at " + origin + "/packing");
    await expect.poll(() => holding, { timeout: 25_000 }).toBe(true);
    const opened = await tabs();
    expect(opened).toEqual([expect.objectContaining({ live: true, agent_id: agent.id })]);
    const tab = opened[0]!.id;
    const use = { tab, agent_id: agent.id, age_ms: 0 };
    expect(await recent(first)).toEqual([{ ...use, chat: "this" }]);
    expect(await recent(main.id)).toEqual([{ ...use, chat: "other" }]);
    await panel.getByRole("button", { name: "Open in full" }).click();
    await expect(page).toHaveURL(app.url + "/chat/" + first);
    await button("Browse beside chat").click();
    await expect(picker).toContainText("Leela (agent) used this tab from this chat in the last 2 minutes");
    await page.screenshot({ path: info.outputPath("side-busy.png") });
    await page.keyboard.press("Escape");
    await page
      .getByRole("navigation", { name: "Side chats" })
      .getByRole("link", { name: "Main chat" })
      .click();
    await button("Browse beside chat").click();
    await expect(picker).toContainText("Leela (agent) used this tab from another chat in the last 2 minutes");
    await expect(picker).not.toContainText(/Count the cartons|Workshop records|Carton count|\/packing/);
    await page.screenshot({ path: info.outputPath("main-busy.png") });
    await page.keyboard.press("Escape");
    release.resolve();
    await expect.poll(() => history(first)).toContain("Sheet opened.");
    await expect.poll(async () => (await recent(main.id))[0]?.age_ms).toBeGreaterThan(0);

    let siblingRead: unknown, mainRead: unknown;
    app.ai.turns = [
      {
        when: "Check from the sidebar",
        steps: [
          snapshot(tab),
          ([out]) => {
            siblingRead = out;
            return { text: "Sidebar check finished." };
          },
        ],
      },
      {
        when: "Check from dispatch",
        steps: [
          snapshot(tab),
          ([out]) => {
            mainRead = out;
            return { text: "Dispatch check finished." };
          },
        ],
      },
    ];
    const sibling = await createSide(main, "Packing audit", "More for Leela");
    await writeBeside("Check from the sidebar");
    await expect(panel.getByText("Sidebar check finished.", { exact: true })).toBeVisible({
      timeout: 20_000,
    });
    expect(siblingRead).toEqual(expect.stringContaining("Carton count 37"));
    expect(await history(sibling)).not.toContain("Sheet opened.");
    expect(await history(main.id)).toBe("[]");
    await send(main.id, "Check from dispatch");
    await expect.poll(() => history(main.id), { timeout: 20_000 }).toContain("Dispatch check finished.");
    expect(mainRead).toEqual(expect.stringContaining("Carton count 37"));
    expect(await history(first)).not.toMatch(/Sidebar check|Dispatch check/);
    expect(await tabs()).toEqual([expect.objectContaining({ id: tab, live: true })]);
  } finally {
    release.resolve();
  }
});

test("moving a queued request to a side chat lets it read the busy main tab without copying the main transcript", async ({
  app,
  page,
}) => {
  test.setTimeout(80_000);
  const ws = await app.workspace("Ink workshop");
  const main = (await app.call("conversations.create", { title: "Ink order" }, ws)) as Conversation;
  const { panel, send, history, tabs, recent } = desk(app, page, ws);
  const release = Promise.withResolvers<void>();
  let holding = false;
  app.ai.asked = [];
  app.ai.turns = [
    {
      when: "Keep my invoice here",
      steps: [
        openPage("/ink"),
        async () => {
          holding = true;
          await release.promise;
          return { text: "Invoice checked." };
        },
      ],
    },
  ];
  try {
    await send(main.id, "Keep my invoice here and open " + origin + "/ink");
    await expect.poll(() => holding, { timeout: 25_000 }).toBe(true);
    const [ink] = await tabs();
    expect(ink).toMatchObject({ agent_id: main.agent_ids[0], live: true });
    const question = "Check the ink batch in parallel";
    let read: unknown;
    app.ai.turns.push({
      when: question,
      steps: [
        snapshot(ink!.id),
        ([out]) => {
          read = out;
          return { text: "Batch checked." };
        },
      ],
    });
    expect(await send(main.id, question, { mode: "queue" })).toMatchObject({ delivery: "queued" });
    await app.open(page, "/chat/" + main.id, ws);
    const queue = page.getByRole("region", { name: "Waiting in line" });
    await queue.getByRole("button", { name: "Move", exact: true }).click();
    await page.getByRole("menuitem", { name: "Move to side chat" }).click();
    await expect(panel.getByText("Batch checked.", { exact: true })).toBeVisible({ timeout: 20_000 });
    await expect(queue).toBeHidden();
    const chats = (await app.call("conversations.list", {}, ws)) as Conversation[];
    const side = chats.find((c) => c.kind === "side")!;
    expect(side).toMatchObject({ parent_id: main.id, agent_ids: main.agent_ids });
    expect(await history(side.id)).toContain(question);
    const request = app.ai.asked.find((r) => JSON.stringify(r.input).includes(question));
    expect(JSON.stringify(request?.input)).toContain(question);
    expect(JSON.stringify(request?.input)).not.toMatch(/Keep my invoice|Ink batch 82|\/ink/);
    expect(read).toEqual(expect.stringContaining("Ink batch 82"));
    expect(await recent(side.id)).toEqual([
      { tab: ink!.id, agent_id: main.agent_ids[0], age_ms: 0, chat: "other" },
    ]);
    release.resolve();
    await expect.poll(() => history(main.id)).toContain("Invoice checked.");
    expect(await history(main.id)).not.toMatch(/in parallel|Batch checked/);
    expect(await app.call("messages.queue", { conversation_id: main.id }, ws)).toEqual([]);
  } finally {
    release.resolve();
  }
});

test("a private message branch and a temporary question have text context but no browser tools or page contents", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Labels");
  const main = (await app.call("conversations.create", { title: "Label order" }, ws)) as Conversation;
  const { button, panel, send, history, tabs, writeBeside } = desk(app, page, ws);
  const source = "Review the label samples";
  const branch = "What label are we reviewing?";
  const temporary = "What is the order about?";
  app.ai.turns = [
    { when: source, steps: [openPage("/ink"), () => ({ text: "Samples ready." })] },
    { when: branch, steps: [() => ({ text: "A sample label." })] },
    { when: temporary, steps: [() => ({ text: "Label samples." })] },
  ];
  await send(main.id, source);
  await expect.poll(() => history(main.id), { timeout: 25_000 }).toContain("Samples ready.");
  const [ink] = await tabs();
  expect(ink).toMatchObject({ agent_id: main.agent_ids[0], live: true });
  app.ai.asked = [];
  await app.open(page, "/chat/" + main.id, ws);
  const row = page.getByRole("article", { name: "You said" }).filter({ hasText: source });
  await row.getByRole("button", { name: "More for this message" }).click();
  await page.getByRole("menuitem", { name: "Start a private side chat" }).click();
  const form = page.getByRole("dialog", { name: "Start a private side chat" });
  await form.getByRole("textbox", { name: "Name" }).fill("Label question");
  await form.getByRole("button", { name: "Open side chat" }).click();
  await expect(panel.getByText("Private side chat · Text messages only")).toBeVisible();
  await writeBeside(branch);
  await expect(panel.getByText("A sample label.", { exact: true })).toBeVisible();
  await panel.getByRole("button", { name: "Close panel" }).click();
  await button("More for this conversation").click();
  await page.getByRole("menuitem", { name: "Ask something on the side" }).click();
  const box = panel.getByRole("textbox", { name: "Side question" });
  await box.fill(temporary);
  await box.press("Control+Enter");
  await expect(panel.getByRole("article").last()).toHaveText("Label samples.");
  for (const question of [branch, temporary]) {
    const requests = app.ai.asked.filter((r) => JSON.stringify(r.input).includes(question));
    expect(requests).toHaveLength(1);
    expect(requests[0]!.tools ?? []).toEqual([]);
    const input = JSON.stringify(requests[0]!.input);
    expect(input).toContain(source);
    expect(input).not.toContain(ink!.id);
    expect(input).not.toMatch(/Ink batch 82|Workshop records/);
  }
  expect(await history(main.id)).not.toMatch(/What label|What is the order/);
});

test("main and side mentions each share one isolated tab without passing access to the other chat", async ({
  app,
  page,
}, info) => {
  test.setTimeout(110_000);
  const ws = await app.workspace("Print desk");
  const { button, panel, picker, send, history, tabs, createSide } = desk(app, page, ws);
  const main = (await app.call("conversations.create", { title: "Proofs" }, ws)) as Conversation;
  const agent_ids = main.agent_ids;
  const channel = (await app.call(
    "conversations.create",
    { title: "Packing team", kind: "group", agent_ids },
    ws,
  )) as Conversation;
  const topic = (await app.call(
    "conversations.discuss",
    { title: "Returns", channel_id: channel.id },
    ws,
  )) as Conversation;
  const inbox = (await app.call(
    "conversations.create",
    { title: "Customer notes", about: { type: "inbox_person", id: "sample" }, agent_ids },
    ws,
  )) as Conversation;
  const target = { to: agent_ids, expected_agents: agent_ids };
  const sent: MessageSend[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  app.ai.turns = [
    { when: "Start packing", steps: [openPage("/packing"), () => ({ text: "Packing ready." })] },
    { when: "Start ink", steps: [openPage("/ink"), () => ({ text: "Ink ready." })] },
  ];
  await send(channel.id, "Start packing at " + origin + "/packing", target);
  await expect.poll(() => history(channel.id), { timeout: 25_000 }).toContain("Packing ready.");
  await send(inbox.id, "Start ink at " + origin + "/ink", target);
  await expect.poll(() => history(inbox.id), { timeout: 25_000 }).toContain("Ink ready.");
  const opened = await tabs();
  expect(opened).toHaveLength(2);
  const packing = opened.find((t) => t.url === origin + "/packing")!;
  const ink = opened.find((t) => t.url === origin + "/ink")!;
  expect(packing).toMatchObject({ agent_id: agent_ids[0], live: true });
  expect(ink).toMatchObject({ agent_id: agent_ids[0], live: true, profile_id: packing.profile_id });

  async function check(chat: string, question: string, tab: Tab, visible: Tab[], mention?: "main" | "side") {
    let list: unknown, read: unknown;
    const reply = "Check " + app.ai.turns.length + " finished.";
    app.ai.turns.push({
      when: question,
      steps: [
        () => ({ tool: { name: "browser.tabs", input: {} } }),
        snapshot(tab.id),
        ([rows, out]) => {
          list = rows;
          read = out;
          return { text: reply };
        },
      ],
    });
    if (mention) {
      const before = sent.length;
      await expect(page).toHaveURL(app.url + "/chat/" + chat);
      const box = page.locator("[data-chat-main] textarea[data-message]");
      await box.fill(question);
      await box.press("End");
      await box.pressSequentially(" @tab:");
      const choices = page.getByRole("listbox", { name: "Mention a browser tab" });
      await expect(choices.getByRole("option")).toHaveCount(2);
      await expect(choices).not.toContainText(/Workshop records|\/packing|\/ink|Packing team|Customer notes/);
      await choices
        .getByRole("option")
        .filter({ hasText: tab.id.slice(-6) })
        .click();
      const chip = page.getByRole("status").filter({ hasText: "Only the tab ID" });
      await expect(chip).toContainText(tab.id.slice(-6));
      expect(sent).toHaveLength(before);
      expect(await history(chat)).not.toContain(question);
      await expect(button("Send and post result in main chat")).toHaveCount(0);
      await page.screenshot({ path: info.outputPath(mention + "-mention.png") });
      await button("Send").click();
      await expect.poll(() => sent.length).toBe(before + 1);
      expect(sent[before]).toMatchObject({ conversation_id: chat, ...target, browser_tab: tab.id });
      expect(sent[before]?.text).toContain("Use only browser tab " + tab.id);
      expect(sent[before]?.page_excerpt).toBeUndefined();
      expect(JSON.stringify(sent)).not.toMatch(/Workshop records|Carton count|Ink batch|127\.0\.0\.1/);
    } else {
      await send(chat, question, target);
    }
    await expect.poll(() => history(chat), { timeout: 20_000 }).toContain(reply);
    expect(list).toEqual(expect.stringContaining('<outside source="browser.tabs">'));
    const rows = JSON.parse(String(list).replace(/^<outside[^>]*>|<\/outside>$/g, "")) as Tab[];
    expect(rows.map((row) => row.id)).toEqual(visible.map((t) => t.id));
    if (visible.includes(tab)) {
      expect(read).toEqual(expect.stringContaining(tab === packing ? "Carton count 37" : "Ink batch 82"));
    } else {
      expect(read).toMatchObject({ error: { code: "denied" } });
      expect(JSON.stringify(read)).not.toMatch(
        /Ink batch 82|Carton count 37|Workshop records|\/packing|\/ink/,
      );
    }
  }
  await check(channel.id, "Team tries inbox", ink, [packing]);
  await check(inbox.id, "Inbox tries team", packing, [ink]);
  await check(topic.id, "Discussion tries team", packing, []);
  async function openSidePicker(id: string, eligible: boolean) {
    await panel.getByRole("button", { name: "Open in full" }).click();
    await expect(page).toHaveURL(app.url + "/chat/" + id);
    await button("Browse beside chat").click();
    await expect(picker.getByText(/used this tab from another chat/)).toHaveCount(2);
    await expect(picker).not.toContainText(/Workshop records|\/packing|\/ink|Packing team|Customer notes/);
    await expect(picker.getByRole("button", { name: /Mention tab/ })).toHaveCount(eligible ? 2 : 0);
    if (eligible) await page.screenshot({ path: info.outputPath("side-picker.png") });
    await page.keyboard.press("Escape");
  }
  const sideNav = page.getByRole("navigation", { name: "Side chats" });
  const back = sideNav.getByRole("link", { name: "Main chat" });
  await app.open(page, "/chat/" + channel.id, ws);
  const teamSide = await createSide(channel, "Packing follow-up");
  await openSidePicker(teamSide, false);
  await check(teamSide, "Team side tries packing", packing, []);
  await page.goto(app.url + "/chat/" + inbox.id);
  const inboxSide = await createSide(inbox, "Customer follow-up");
  await openSidePicker(inboxSide, false);
  await check(inboxSide, "Inbox side tries ink", ink, []);
  await page.goto(app.url + "/chat/" + main.id);
  const side = await createSide(main, "Second proof");
  await openSidePicker(side, true);
  await button("Tools").click();
  await expect(page.getByRole("menuitem", { name: "Mention a browser tab" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Choose a connected tool" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await back.click();
  await check(main.id, "Main tries team", packing, []);
  await check(main.id, "Review chosen team tab", packing, [packing], "main");
  // Quoting the exact words that accompany a mention cannot reproduce the grant.
  await check(
    side,
    "Use only browser tab " + packing.id + " for this request. If it is unavailable, ask me.",
    packing,
    [],
  );
  expect(await history(side)).not.toContain("Review chosen team tab");

  await sideNav.getByRole("button", { name: "Second proof" }).click();
  await panel.getByRole("button", { name: "Open in full" }).click();
  await check(side, "Side reads chosen ink tab", ink, [ink], "side");
  await back.click();
  // Returning a result shares just that reply, even when the side task reads its granted tab.
  await sideNav.getByRole("button", { name: "Second proof" }).click();
  const question = "Return a short status";
  let resultRead: unknown;
  app.ai.turns.push({
    when: question,
    steps: [
      snapshot(ink.id),
      ([out]) => {
        resultRead = out;
        return { text: "The proof is ready." };
      },
    ],
  });
  await panel.locator("textarea[data-message]").fill(question);
  await panel.getByRole("button", { name: "Send and post result in main chat" }).click();
  const parent = page.locator("[data-chat-main]").getByRole("log");
  await expect(parent.getByText("Result from a side chat", { exact: true })).toBeVisible({ timeout: 20_000 });
  await expect(parent.getByText("The proof is ready.", { exact: true })).toBeVisible();
  await expect(parent.getByRole("link", { name: "Open original reply" })).toHaveAttribute(
    "href",
    new RegExp("/chat/" + side + "\\?message=msg_"),
  );
  expect(resultRead).toEqual(expect.stringContaining("Ink batch 82"));
  await expect(parent).not.toContainText(/Side reads chosen ink tab|Return a short status|Ink batch 82/);
  await page.screenshot({ path: info.outputPath("side-result.png") });
  // Check before supplying the ID ourselves in the denied snapshot attempt.
  expect(await history(main.id)).not.toContain(ink.id);
  await check(main.id, "Main tries ink after the result", ink, [packing]);
  expect(await history(main.id)).not.toMatch(/Ink batch 82|Side reads chosen ink tab|Return a short status/);
});

test("a saved side mention stays unsent if its parent becomes a team during review", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Proof desk");
  const main = (await app.call("conversations.create", { title: "Proofs" }, ws)) as Conversation;
  const other = (await app.call("agents.create", { name: "Ravi" }, ws)) as Agent;
  await app.call("browser.open", { url: origin + "/packing" }, ws);
  let reviewing = false;
  let resume: (() => void) | undefined;
  const sent: MessageSend[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "messages.send") sent.push(frame.input);
      if (reviewing && frame.op === "conversations.get" && frame.input.id === main.id && !resume)
        resume = () => server.send(message);
      else server.send(message);
    });
  });
  const { panel, createSide, history } = desk(app, page, ws);
  await app.open(page, "/chat/" + main.id, ws);
  const side = await createSide(main, "Review cartons");
  const box = panel.locator("textarea[data-message]");
  await box.pressSequentially("Read this @tab:");
  await page.getByRole("listbox", { name: "Mention a browser tab" }).getByRole("option").click();
  await expect(panel.getByText(/Only the tab ID is added/)).toBeVisible();
  reviewing = true;
  await panel.getByRole("button", { name: "Send", exact: true }).click();
  await expect.poll(() => !!resume).toBe(true);
  await app.call("conversations.update", { id: main.id, agent_ids: [...main.agent_ids, other.id] }, ws);
  resume!();
  await expect(page.getByText(/Couldn’t confirm this tab and agent/).first()).toBeVisible();
  await expect(box).toHaveValue("Read this ");
  await expect(panel.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  expect(sent).toEqual([]);
  expect(await history(side)).toBe("[]");
});

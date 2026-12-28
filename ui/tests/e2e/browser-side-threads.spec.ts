import { createServer } from "node:http";
import type { Agent, Conversation, MessageSend, RecentTabUse, Tab } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const site = createServer((_request, response) => {
  response.setHeader("content-type", "text/html; charset=utf-8");
  response.end("<!doctype html><title>Private fixture title</title><h1>Sample stock notes</h1>");
});
let port: number;
test.beforeAll(async () => {
  port = await listenLocal(site, 0);
});
test.afterAll(async () => {
  await closeLocal(site);
});

test("a side thread can use its main chat's tab while a different agent needs an explicit share", async ({
  app,
  page,
}) => {
  test.setTimeout(100_000);
  const ws = await app.workspace("Stock desk");
  const main = (await app.call("conversations.create", { title: "Stock review" }, ws)) as Conversation;
  const side = (await app.call(
    "conversations.create",
    { title: "Count cartons", parent_id: main.id, kind: "side", agent_ids: main.agent_ids },
    ws,
  )) as Conversation;
  const otherAgent = (await app.call(
    "agents.create",
    { name: "Mira", provider_id: "openai", autonomy: "autonomous" },
    ws,
  )) as Agent;
  const independent = (await app.call(
    "conversations.create",
    { title: "Independent check", agent_ids: [otherAgent.id] },
    ws,
  )) as Conversation;
  const unshared = (await app.call(
    "conversations.create",
    { title: "Another independent check", agent_ids: [otherAgent.id] },
    ws,
  )) as Conversation;
  const url = `http://127.0.0.1:${port}/stock`;
  let tab = "";
  let holding = false;
  let release!: () => void;
  const held = new Promise<void>((resolve) => (release = resolve));
  let sideRead: unknown, beforeShare: unknown, afterShare: unknown, otherRead: unknown;
  const snapshot = () => ({ tool: { name: "browser.snapshot", input: { tab } } });
  app.ai.turns = [
    {
      when: "Open stock notes",
      steps: [
        () => ({ tool: { name: "browser.open", input: { url, keep: true } } }),
        async () => {
          holding = true;
          await held;
          return { text: "Stock notes opened." };
        },
      ],
    },
    {
      when: "Read from the side",
      steps: [snapshot, (out) => ((sideRead = out[0]), { text: "Side read finished." })],
    },
    {
      when: "Try before sharing",
      steps: [snapshot, (out) => ((beforeShare = out[0]), { text: "First check finished." })],
    },
    {
      when: "Read the shared tab",
      steps: [snapshot, (out) => ((afterShare = out[0]), { text: "Shared check finished." })],
    },
    {
      when: "Try the other chat",
      steps: [snapshot, (out) => ((otherRead = out[0]), { text: "Other check finished." })],
    },
  ];
  const send = (conversation_id: string, text: string) =>
    app.call("messages.send", { conversation_id, text }, ws);
  const messages = (conversation_id: string) =>
    app.call("messages.list", { conversation_id }, ws).then((rows) => JSON.stringify(rows));
  const recent = (conversation_id: string) =>
    app.call("browser.recent_use", { conversation_id }, ws) as Promise<RecentTabUse[]>;
  const sent: MessageSend[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const frame = JSON.parse(String(payload));
      if (frame.op === "messages.send") sent.push(frame.input);
    }),
  );
  const button = (name: string) => page.getByRole("button", { name, exact: true });

  try {
    await send(main.id, "Open stock notes at " + url);
    await expect.poll(() => holding, { timeout: 25_000 }).toBe(true);
    const tabs = (await app.call("browser.tabs", {}, ws)) as Tab[];
    expect(tabs).toEqual([expect.objectContaining({ agent_id: main.agent_ids[0], live: true })]);
    tab = tabs[0]!.id;
    expect(await recent(main.id)).toEqual([{ tab, agent_id: main.agent_ids[0], age_ms: 0, chat: "this" }]);
    expect(await recent(side.id)).toEqual([{ tab, agent_id: main.agent_ids[0], age_ms: 0, chat: "other" }]);

    await send(side.id, "Read from the side");
    await expect.poll(() => messages(side.id), { timeout: 20_000 }).toContain("Side read finished.");
    expect(sideRead).toEqual(expect.stringContaining("Sample stock notes"));
    // The side's own read must not hide the main chat's still-active use.
    expect(await recent(side.id)).toEqual([{ tab, agent_id: main.agent_ids[0], age_ms: 0, chat: "other" }]);
    await app.open(page, "/chat/" + side.id, ws);
    await button("Browse beside chat").click();
    const picker = page.getByRole("dialog", { name: "Browse beside chat" });
    await expect(picker).toContainText("used this tab from another chat in the last 2 minutes");
    await expect(picker).not.toContainText(/Stock review|Private fixture title|Sample stock notes/);
    await page.keyboard.press("Escape");

    await send(independent.id, "Try before sharing");
    await expect.poll(() => messages(independent.id), { timeout: 20_000 }).toContain("First check finished.");
    expect(beforeShare).toMatchObject({ error: { code: "denied" } });
    expect(JSON.stringify(beforeShare)).not.toContain("Sample stock notes");

    await page.goto(app.url + "/chat/" + independent.id);
    const box = page.locator("textarea[data-message]").last();
    await box.fill("Read the shared tab");
    await button("Browse beside chat").click();
    await button("Mention tab 1 in this draft").click();
    expect(sent).toEqual([]);
    await button("Send").click();
    await expect.poll(() => sent.length).toBe(1);
    expect(sent[0]).toMatchObject({ conversation_id: independent.id, to: [otherAgent.id], browser_tab: tab });
    await expect
      .poll(() => messages(independent.id), { timeout: 20_000 })
      .toContain("Shared check finished.");
    expect(afterShare).toEqual(expect.stringContaining("Sample stock notes"));
    await send(unshared.id, "Try the other chat");
    await expect.poll(() => messages(unshared.id), { timeout: 20_000 }).toContain("Other check finished.");
    expect(otherRead).toMatchObject({ error: { code: "denied" } });
    expect(JSON.stringify(otherRead)).not.toContain("Sample stock notes");

    release();
    await expect.poll(() => messages(main.id), { timeout: 20_000 }).toContain("Stock notes opened.");
    await expect.poll(async () => (await recent(side.id))[0]?.age_ms).toBeGreaterThan(0);
  } finally {
    release();
  }
});

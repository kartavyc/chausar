import { openSidebarTools } from "./sidebar-tools";
import type { Page } from "@playwright/test";
import type {
  Agent,
  Conversation,
  File,
  Issued,
  Me,
  Message,
  MessageSent,
  Routine,
  RoutineLog,
  Run,
  RunCall,
} from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

// Keep the disposable member and local client credentials out of artifacts.
test.use({ trace: "off", screenshot: "off", video: "off" });

const draft = "Hold the foil estimate until the buyer confirms.";

const staleMenu = "This agent changed. Open its menu again before continuing.";

async function desk(app: Stage, page: Page) {
  const ws = await app.workspace("Sample print shop");
  const ira = (await app.call("agents.create", { name: "Ira", role: "Check print proofs" }, ws)) as Agent;
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const chat = (title: string, agent_ids: string[]) =>
    app.call(
      "conversations.create",
      { kind: agent_ids.length === 1 ? "direct" : "group", title, agent_ids },
      ws,
    ) as Promise<Conversation>;
  const quotes = await chat("Foil estimate", [lead.id]);
  const proofs = await chat("Proof review", [ira.id]);
  const team = await chat("Dispatch desk", [lead.id, ira.id]);
  const send = (c: Conversation, text: string) =>
    app.call("messages.send", { conversation_id: c.id, text, mode: "queue" }, ws) as Promise<MessageSent>;
  const runs = (c: Conversation) => app.call("runs.list", { conversation_id: c.id }, ws) as Promise<Run[]>;
  const history = async (c: Conversation) =>
    ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).toReversed();
  const answer = (when: string, text: string) => app.ai.turns.push({ when, steps: [() => ({ text })] });
  app.ai.asked = [];
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  const path = "http://tauri.localhost/chat/" + quotes.id;
  await page.goto(path);
  const box = page.locator("[data-chat-main] textarea[data-message]");
  await box.fill(draft);
  await openSidebarTools(page);
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const row = nav.locator(`button[data-sidebar-row="a:${ira.id}"]`);
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const check = async (hidden: boolean) => {
    await expect
      .poll(() => app.call("agents.get", { id: ira.id }, ws))
      .toMatchObject({ id: ira.id, state: "active", hidden });
    if (hidden) await expect(row).toHaveCount(0);
    else await expect(row).toBeVisible();
    await expect(page).toHaveURL(path);
    await expect(box).toHaveValue(draft);
    expect(await history(quotes)).toEqual([]);
    expect(await runs(quotes)).toEqual([]);
    expect(JSON.stringify(app.ai.asked)).not.toContain(draft);
  };
  const hide = async () => {
    await row.press("Shift+F10");
    await item("More").press("ArrowRight");
    await item("Keep out of the list").press("Enter");
    await check(true);
  };
  const show = async () => {
    await check(true);
    await nav.getByRole("button", { name: "Hidden and archived agents", exact: true }).press("Enter");
    await item("Ira").press("ArrowRight");
    await expect(item("Show in the list")).toBeEnabled();
    await item("Show in the list").press("Enter");
  };
  const restore = async () => {
    await show();
    // A completed handoff may still be reaching the sidebar. An old menu must
    // leave Ira hidden. Only a new owner selection can show her in that case.
    const stale = page.getByText(staleMenu, { exact: true });
    await expect(row.or(stale).first()).toBeVisible();
    if (await stale.isVisible()) await show();
    await check(false);
  };
  return { ws, ira, lead, chat, proofs, team, send, runs, history, answer, row, item, hide, show, restore };
}

test("the owner can still address a hidden specialist in the team's channel", async ({ app, page }) => {
  const d = await desk(app, page);
  const request = "@Ira check the label proof.";
  const result = "The label has a clear margin.";
  d.answer(request, result);
  await d.hide();
  const { message_id, run_id } = await d.send(d.team, request);
  await expect
    .poll(() => d.runs(d.team))
    .toMatchObject([{ id: run_id, agent_id: d.ira.id, state: "done", result }]);
  const conversation = await d.history(d.team);
  expect(conversation).toMatchObject([
    { id: message_id, sender: { kind: "owner" }, parts: [{ type: "text", text: request }] },
    { run_id, sender: { kind: "agent", agent_id: d.ira.id }, parts: [{ type: "text", text: result }] },
  ]);
  await d.restore();
  await app.call("agents.archive", { id: d.ira.id }, d.ws);
  await expect(d.send(d.team, request)).rejects.toThrow(/The agent for this message changed/);
  expect(await d.history(d.team)).toEqual(conversation);
  expect(app.ai.asked).toHaveLength(1);
});

test("the lead can send text to a hidden teammate without expanding file access", async ({ app, page }) => {
  const d = await desk(app, page);
  const chat = await d.chat("Layout questions", [d.lead.id]);
  const when = "Ask Ira to check the type size.";
  const text = "Check the type size on the insert.";
  const result = "The type is twelve points.";
  const privateNote = "Private wholesale price for blue stock";
  const { id, version, sha256 } = (await app.call(
    "files.write",
    { path: "estimate.txt", text: privateNote },
    d.ws,
  )) as File;
  const input = { to: d.ira.id, text };
  app.ai.turns.push({
    when,
    steps: [
      () => ({ tool: { name: "agents.message", input: { ...input, files: [{ id, version, sha256 }] } } }),
      () => ({ tool: { name: "agents.message", input } }),
      () => ({ text: "I sent only the question." }),
    ],
  });
  d.answer(text, result);
  await d.hide();
  const sent = await d.send(chat, when);
  await expect.poll(() => d.runs(chat)).toMatchObject([{ state: "done" }]);
  const calls = (await app.call("runs.calls", { id: sent.run_id }, d.ws)) as RunCall[];
  expect(calls).toMatchObject([
    {
      name: "agents.message",
      state: "failed",
      input: { ...input, files: [{ id, version, sha256: "[redacted]" }] },
      output: { code: "denied", message: "Those agents cannot share files in this conversation." },
    },
    { name: "agents.message", state: "done", input, output: { text: "Sent to Ira." } },
  ]);
  await expect
    .poll(async () =>
      ((await app.call("runs.list", {}, d.ws)) as Run[]).filter((r) => r.parent_run_id === sent.run_id),
    )
    .toMatchObject([{ agent_id: d.ira.id, state: "done", result }]);
  expect(JSON.stringify(app.ai.asked)).not.toContain(privateNote);
  await d.restore();
});

test("a scoped local MCP client can send an initial task and follow-up while the agent is hidden", async ({
  clientApiApp: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const d = await desk(app, page);
  const member = await pairMember(app, d.ws);
  const { device_id } = (await member.call("people.me", {}, d.ws)) as Me;
  const { key } = (await app.call(
    "devices.mcp_key_issue",
    { name: "Proof integration", device_id, workspace_id: d.ws, bot_ids: [d.ira.id] },
    d.ws,
  )) as Issued;
  const call = async (name: string, args: object) => {
    const res = await fetch(app.url + "/mcp/client", {
      method: "POST",
      headers: { authorization: "Bearer " + key, "content-type": "application/json" },
      body: JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "tools/call",
        params: { name, arguments: args },
      }),
    });
    expect(res.status).toBe(200);
    return (await res.json()).result;
  };
  const initial = "Check the letterhead.";
  const follow = "Check the address block.";
  d.answer(initial, "The letterhead is aligned.");
  d.answer(follow, "The address fits.");
  const start = () => call("submit_task", { agent_id: d.ira.id, message: initial, wait_seconds: 10 });
  const denied = {
    isError: true,
    content: [{ type: "text", text: "That MCP task or agent is unavailable." }],
  };
  const first = await start();
  expect(first).toMatchObject({ structuredContent: { state: "done", result: "The letterhead is aligned." } });
  const { run_id, revision } = first.structuredContent;
  await d.hide();
  expect(await call("list_agents", {})).toMatchObject({
    structuredContent: { agents: [{ id: d.ira.id, name: d.ira.name }] },
  });
  const next = await call("send_task_message", { run_id, revision, message: follow, wait_seconds: 10 });
  expect(next).toMatchObject({ structuredContent: { state: "done", result: "The address fits." } });
  const fresh = await start();
  expect(fresh).toMatchObject({ structuredContent: { state: "done", result: "The letterhead is aligned." } });
  const ids = [first, next, fresh].map((reply) => reply.structuredContent.run_id);
  for (const id of ids) expect(id).toMatch(/^run_/);
  expect(new Set(ids).size).toBe(3);
  expect(await call("submit_task", { agent_id: d.lead.id, message: initial })).toEqual(denied);
  await app.call(
    "devices.set_agents",
    { id: device_id, workspace_id: d.ws, agents: { [d.ira.id]: "view" } },
    d.ws,
  );
  expect(await call("list_agents", {})).toMatchObject({ structuredContent: { agents: [] } });
  const blocked = async () => {
    const { run_id, revision } = fresh.structuredContent;
    expect(await call("get_task", { run_id })).toEqual(denied);
    expect(await call("send_task_message", { run_id, revision, message: follow })).toEqual(denied);
    expect(await start()).toEqual(denied);
    expect(app.ai.asked).toHaveLength(3);
  };
  await blocked();
  await d.restore();
  await blocked();
});

test("an existing channel teammate hands work to the hidden specialist", async ({ app, page }) => {
  // A hidden row has no Working label. Observe the sidebar's own list refresh,
  // since a completed run in the engine can still be active in the menu.
  let roster: Agent[] = [];
  page.on("websocket", (socket) => {
    if (!socket.url().endsWith("/rpc")) return;
    const reads = new Set<number>();
    socket.on("framesent", ({ payload }) => {
      const { id, op, input } = JSON.parse(String(payload));
      if (op === "agents.list" && input.include_archived) reads.add(id);
    });
    socket.on("framereceived", ({ payload }) => {
      const { id, ok } = JSON.parse(String(payload));
      if (reads.delete(id) && Array.isArray(ok)) roster = ok;
    });
  });
  const d = await desk(app, page);
  const request = "Check the parcel labels before dispatch.";
  const handoff = "@Ira verify the trim marks.";
  const result = "All four trim marks are present.";
  d.answer(request, handoff);
  d.answer("named you in the group", result);
  await d.hide();
  const { message_id, run_id } = await d.send(d.team, request);
  await expect
    .poll(() => d.runs(d.team))
    .toMatchObject([
      { agent_id: d.ira.id, state: "done", result },
      { id: run_id, agent_id: d.lead.id, state: "done", result: handoff },
    ]);
  expect(await d.history(d.team)).toMatchObject([
    { id: message_id, sender: { kind: "owner" }, parts: [{ type: "text", text: request }] },
    { run_id, sender: { kind: "agent", agent_id: d.lead.id }, parts: [{ type: "text", text: handoff }] },
    {
      sender: { kind: "agent", agent_id: d.ira.id },
      state: "complete",
      parts: [{ type: "text", text: result }],
    },
  ]);
  await expect
    .poll(() => roster.find((agent) => agent.id === d.ira.id))
    .toMatchObject({ hidden: true, activity: "idle", unread: 1 });
  await d.restore();
});

test("showing a hidden agent rejects a stale menu when the reply finishes during review", async ({
  app,
  page,
}) => {
  // Delay just the menu's recheck so the real engine finishes the run between
  // selecting Show and checking whether it still applies.
  let reviewing: string | undefined;
  let shows = 0;
  let release: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const { op, input } = JSON.parse(String(raw));
      if (op === "agents.update" && input.hidden === false) shows++;
      if (reviewing && op === "agents.get" && input.id === reviewing) {
        reviewing = undefined;
        release = () => server.send(raw);
      } else server.send(raw);
    });
  });
  const d = await desk(app, page);
  const request = "Check the parcel dimensions.";
  const handoff = "@Ira confirm the size.";
  d.answer(request, handoff);
  const result = "The dimensions match.";
  const finish = Promise.withResolvers<void>();
  app.ai.turns.push({
    when: "named you in the group",
    steps: [
      async () => {
        await finish.promise;
        return { text: result };
      },
    ],
  });
  try {
    await d.send(d.team, request);
    await expect(d.row).toHaveAccessibleName(/^Ira\s*, Working$/);
    await d.hide();
    reviewing = d.ira.id;
    await d.show();
    await expect.poll(() => !!release).toBe(true);
  } finally {
    finish.resolve();
  }
  await expect
    .poll(() => d.runs(d.team))
    .toMatchObject([
      { agent_id: d.ira.id, state: "done", result },
      { agent_id: d.lead.id, state: "done", result: handoff },
    ]);
  release!();
  await expect(page.getByText(staleMenu, { exact: true })).toBeVisible();
  expect(shows).toBe(0);
  await expect(d.row).toHaveCount(0);
  expect(await app.call("agents.get", { id: d.ira.id }, d.ws)).toMatchObject({
    state: "active",
    activity: "idle",
    hidden: true,
  });
  await d.show();
  await expect(d.row).toBeVisible();
  expect(shows).toBe(1);
  expect(await app.call("agents.get", { id: d.ira.id }, d.ws)).toMatchObject({ hidden: false });
});

test("a saved routine still runs for the hidden specialist", async ({ app, page }) => {
  const d = await desk(app, page);
  const prompt = "Count the jobs waiting for proof approval.";
  const result = "Two proof approvals are due.";
  d.answer(prompt, result);
  const { id } = (await app.call(
    "routines.save",
    { title: "Proof count", schedule: { every: "1d" }, do: { agent_id: d.ira.id, prompt } },
    d.ws,
  )) as Routine;
  await d.hide();
  await app.call("routines.run_now", { id }, d.ws);
  const log = () => app.call("routines.history", { id }, d.ws) as Promise<RoutineLog[]>;
  await expect
    .poll(log)
    .toMatchObject([{ outcome: "done", source: "manual", agent_step: true, note: result }]);
  const [entry] = await log();
  expect(entry?.thread_id).toBeTruthy();
  expect(await app.call("runs.list", { conversation_id: entry!.thread_id }, d.ws)).toMatchObject([
    { agent_id: d.ira.id, state: "done", result },
  ]);
  await d.restore();
});

test("hiding during a reply preserves the direct queue, history, access and unsent drafts", async ({
  app,
  page,
}) => {
  const d = await desk(app, page);
  const input = { conversation_id: d.proofs.id };
  const queue = () => app.call("messages.queue", input, d.ws);
  const member = await pairMember(app, d.ws);
  const { device_id } = (await member.call("people.me", {}, d.ws)) as Me;
  await app.call(
    "devices.set_agents",
    { id: device_id, workspace_id: d.ws, agents: { [d.lead.id]: "chat" } },
    d.ws,
  );
  const privateHistory = async () => {
    expect(await member.call("agents.list", {}, d.ws)).toMatchObject([{ id: d.lead.id }]);
    await expect(member.call("messages.list", input, d.ws)).rejects.toThrow(/not in this workspace/);
    await expect(member.call("conversations.get", { id: d.team.id }, d.ws)).rejects.toThrow(
      /not in this workspace/,
    );
  };
  const original = "How many inserts are on the ticket?";
  const count = "The ticket has forty inserts.";
  const review = "Review the paper sample.";
  const stock = "The paper is uncoated.";
  const next = "Check the first proof.";
  const front = "The front is aligned.";
  const last = "Check the reverse too.";
  const back = "The reverse is clear.";
  const held = "Recheck the final price before printing.";
  // Keep the provider busy until both sides of the hide action are in the same queue.
  const finish = Promise.withResolvers<void>();
  d.answer(original, count);
  app.ai.turns.push({
    when: review,
    steps: [
      async () => {
        await finish.promise;
        return { text: stock };
      },
    ],
  });
  d.answer(next, front);
  d.answer(last, back);
  const before = await d.send(d.proofs, original);
  await expect
    .poll(() => d.runs(d.proofs))
    .toMatchObject([{ id: before.run_id, state: "done", agent_id: d.ira.id, result: count }]);
  const previous = await d.history(d.proofs);
  expect(previous).toHaveLength(2);
  await privateHistory();
  const current = await d.send(d.proofs, review);
  let first: MessageSent, second: MessageSent, edit: MessageSent;
  try {
    await expect.poll(() => app.ai.asked?.length).toBe(2);
    await expect(d.row).toHaveAccessibleName(/^Ira\s*, Working$/);
    first = await d.send(d.proofs, next);
    expect(first.delivery).toBe("queued");
    await d.hide();
    await privateHistory();
    second = await d.send(d.proofs, last);
    expect(second.delivery).toBe("queued");
    edit = await d.send(d.proofs, held);
    await app.call("messages.queue_hold", { id: edit.message_id }, d.ws);
    expect(await queue()).toMatchObject([
      { id: first.message_id, state: "waiting", text: next },
      { id: second.message_id, state: "waiting", text: last },
      { id: edit.message_id, state: "held", text: held },
    ]);
    expect(await app.call("runs.get", { id: current.run_id }, d.ws)).toMatchObject({
      agent_id: d.ira.id,
      state: "working",
    });
  } finally {
    finish.resolve();
  }
  await expect
    .poll(() => d.runs(d.proofs), { timeout: 15000 })
    .toMatchObject(
      [back, front, stock, count].map((result) => ({ agent_id: d.ira.id, state: "done", result })),
    );
  const complete = await d.history(d.proofs);
  expect(complete.slice(0, 2)).toEqual(previous);
  const exchanges = [
    [current, review, stock],
    [first, next, front],
    [second, last, back],
  ] as const;
  expect(complete.slice(2)).toMatchObject(
    exchanges.flatMap(([sent, request, result]) => [
      { id: sent.message_id, sender: { kind: "owner" }, parts: [{ type: "text", text: request }] },
      {
        sender: { kind: "agent", agent_id: d.ira.id },
        state: "complete",
        parts: [{ type: "text", text: result }],
      },
    ]),
  );
  await privateHistory();
  await d.restore();
  await privateHistory();
  expect(await d.history(d.proofs)).toEqual(complete);
  expect(await queue()).toMatchObject([{ id: edit.message_id, state: "held", text: held }]);
  expect(JSON.stringify(app.ai.asked)).not.toContain(held);
  await d.row.press("Shift+F10");
  await d.item("More").press("ArrowRight");
  await d.item("Chat history").press("Enter");
  const dialog = page.getByRole("dialog", { name: "Chat history", exact: true });
  const link = dialog.getByRole("link", { name: /Proof review/ });
  await expect(link).toBeVisible();
  await expect(dialog).not.toContainText(count);
  await link.click();
  await expect(page).toHaveURL("http://tauri.localhost/chat/" + d.proofs.id);
  const replies = page.getByRole("article", { name: "Ira said" });
  await expect(replies).toHaveCount(4);
  await expect(replies).toContainText([count, stock, front, back]);
  await expect(page.locator("[data-chat-main] textarea[data-message]")).toHaveValue("");
});

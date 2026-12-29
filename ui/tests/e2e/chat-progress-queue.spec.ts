import { randomUUID } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import type { Agent, Conversation, Message, MessageSent, Run } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const language of ["en", "hi"] as const) {
  test(`a pending agent session follows current work without holding or repeating messages in ${language}`, async ({
    fresh,
    page,
  }) => {
    const original = { provider_id: "openai", model: "small-test-1" };
    const next = { provider_id: "openai", model: "gpt-5-fixture-next" };
    fresh.ai.models = [original.model, next.model];
    await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await fresh.workspace("Pottery studio");
    const { id } = (await fresh.call("agents.lead", {}, ws)) as Agent;
    const choose = (ai: typeof original) => fresh.call("agents.update", { id, ai }, ws);
    await choose(original);
    const chat = (await fresh.call("conversations.create", { agent_ids: [id] }, ws)) as Conversation;
    const send = (text: string) =>
      fresh.call("messages.send", { conversation_id: chat.id, text, mode: "queue" }, ws);
    const first = Promise.withResolvers<void>();
    const second = Promise.withResolvers<void>();
    fresh.ai.asked = [];
    fresh.ai.turns.push(
      {
        when: "Count bowls",
        steps: [
          async () => {
            await first.promise;
            return { text: "Two bowls." };
          },
        ],
      },
      {
        when: "Count mugs",
        steps: [
          async () => {
            await second.promise;
            return { text: "Three mugs." };
          },
        ],
      },
    );
    try {
      await send("Count bowls");
      await expect.poll(() => fresh.ai.asked?.length).toBe(1);
      await send("Count mugs");
      await send("Count plates");
      await page.setViewportSize({ width: 360, height: 800 });
      await page.addInitScript(
        (language) => localStorage.setItem("chausar.prefs", JSON.stringify({ language })),
        language,
      );
      await fresh.open(page, "/chat/" + chat.id, ws);
      const hi = language === "hi";
      const queue = page.getByRole("region", { name: hi ? "कतार में" : "Waiting in line" });
      const notice = queue.getByRole("status").filter({ hasText: hi ? "AI का नया सत्र" : "a new AI session" });
      await expect(queue).toContainText("Count mugs");
      await expect(notice).toHaveCount(0);
      await choose(next);
      await expect(notice).toBeVisible();
      await expect(queue).not.toContainText(/gpt-5-fixture|small-test|openai/i);
      expect(await queue.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
      await page.reload();
      await expect(notice).toBeVisible();
      await choose(original);
      await expect(notice).toHaveCount(0);
      await expect(queue).toContainText("Count mugs");
      await choose(next);
      await expect(notice).toBeVisible();
      expect(fresh.ai.asked).toMatchObject([{ model: original.model }]);
      first.resolve();
      await expect.poll(() => fresh.ai.asked?.length).toBe(2);
      await expect(queue).toContainText("Count plates");
      await expect(notice).toHaveCount(0);
      second.resolve();
      await expect(queue).toHaveCount(0);
      await expect
        .poll(() => fresh.ai.asked?.map((r) => r.model))
        .toEqual([original.model, next.model, next.model]);
    } finally {
      first.resolve();
      second.resolve();
    }
  });
}

test("a shop owner can follow a failed helper from a replay to the saved reply without double counting", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Willow sign shop");
  const { id } = (await app.call("conversations.create", { title: "Stock check" }, ws)) as Conversation;
  const input = { conversation_id: id };
  const sent = (await app.call(
    "messages.send",
    { ...input, text: "Check the paint order" },
    ws,
  )) as MessageSent;
  const answer = async () =>
    ((await app.call("messages.list", input, ws)) as Message[]).find(
      (m) => m.run_id === sent.run_id && m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(answer).toBeTruthy();
  const message = (await answer())!;
  // A replay of a previously seen observation, plus a different helper with
  // the same role. Only local fixture data is written to the throwaway home.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const add = db.prepare("INSERT INTO message_parts(message_id,idx,item,body) VALUES(?,?,NULL,?)");
    const report = (call: string, state: string, actions: string[]) => ({
      type: "tool",
      name: "provider_helper",
      title: "Provider helper",
      call,
      state,
      input: {
        provider: "claude",
        role: "review",
        status: state,
        actions,
        calls: 4,
        rawInput: "private child notes",
      },
    });
    for (const [i, part] of [
      report("first-private-id", "running", ["search"]),
      { type: "note", text: "Stock review" },
      report("second-private-id", "done", ["web"]),
      report("first-private-id", "failed", ["search", "read"]),
      report("first-private-id", "running", ["search"]),
    ].entries())
      add.run(message.id, message.parts.length + i, JSON.stringify(part));
  } finally {
    db.close();
  }
  const requests = app.ai.seen.length;
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/chat/" + id, ws);
  const list = page.getByRole("main").getByRole("list", { name: "Provider helpers" });
  await expect(list.getByRole("button")).toHaveCount(2);
  const first = list.getByRole("button", { name: /Claude helper · Review \(1\)/ });
  await expect(first).toContainText("Reported a failure");
  await expect(list.getByRole("button", { name: /Review \(2\)/ })).toContainText("Reported finished");
  await first.press("Enter");
  const panel = page.getByRole("tabpanel", { name: "Claude helper · Review (1)" });
  await expect(panel).toContainText("Showing details for 2 of 4 calls.");
  await page.reload();
  await expect(panel.getByRole("list", { name: "Recent actions" }).getByRole("listitem")).toHaveText([
    "Search files",
    "Read a file",
  ]);
  await panel.getByRole("button", { name: "View reply progress" }).press("Enter");
  const progress = page.getByRole("tabpanel", { name: "How this was made" });
  const saved = progress.getByRole("list", { name: "Provider helpers" });
  await expect(saved.getByRole("button")).toHaveCount(2);
  await saved.getByRole("button", { name: /Review \(1\)/ }).press("Space");
  await expect(progress).toContainText("Check the reply for missing work");
  await expect(progress.getByRole("list", { name: "Recorded calls" })).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(/private child notes|private-id|provider_helper/);
  expect(app.ai.seen).toHaveLength(requests);
});

test("an earlier edit, a sign-in and an automatic retry stay separate on a narrow screen", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Clay studio");
  const agents: Agent[] = [];
  for (const name of ["Maya", "Ravi"]) agents.push((await app.call("agents.create", { name }, ws)) as Agent);
  const { id } = (await app.call(
    "conversations.create",
    { title: "Workshop", agent_ids: agents.map((a) => a.id) },
    ws,
  )) as Conversation;
  await app.call("conversations.pause", { id }, ws);
  const send = async (text: string) =>
    (await app.call("messages.send", { conversation_id: id, text }, ws)) as MessageSent;
  const edit = await send("@Maya Check the stock");
  await app.call("messages.queue_hold", { id: edit.message_id }, ws);
  await send("@Ravi Prepare a quote");
  await app.call("conversations.resume", { id }, ws);
  const login = "The AI for this chat needs sign-in or an updated key.";
  const retry = "The AI connection was interrupted. Chausar will try again automatically.";
  // Replay real wait shapes without forcing a sign-out or disrupting a provider.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  const ids = agents.map(() => "run_" + randomUUID().replaceAll("-", ""));
  try {
    db.exec("PRAGMA busy_timeout = 4000; BEGIN");
    const insert =
      db.prepare(`INSERT INTO runs(id,workspace_id,conversation_id,agent_id,root_run_id,depth,kind,title,state,budget,choice,autonomy,actor,created_at,started_at,updated_at)
      VALUES(?,?,?,?,?,0,'chat','Check supplies','waiting','{}','{}','prepare','{"kind":"owner"}',?,?,?)`);
    const hold =
      db.prepare(`INSERT INTO run_waits(id,workspace_id,run_id,kind,key,title,until,state,created_at,updated_at)
      VALUES(?,?,?,'provider','provider:openai',?,?,'open',?,?)`);
    for (const [i, agent] of agents.entries()) {
      const now = Date.now() - 1000 + i;
      const run = ids[i]!;
      insert.run(run, ws, id, agent.id, run, now, now, now);
      hold.run(
        "wait_" + randomUUID().replaceAll("-", ""),
        ws,
        run,
        i === 0 ? login : retry,
        i === 0 ? null : now + 600_000,
        now,
        now,
      );
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + id, ws);
  const main = page
    .getByRole("status")
    .filter({ has: page.getByRole("button", { name: "See progress and steps" }) });
  await expect(main).toContainText("Maya");
  await expect(main).toContainText(login);
  await expect(main.getByRole("button", { name: "AI settings" })).toBeVisible();
  const queue = page.getByRole("region", { name: "Waiting in line" });
  await expect(queue).toContainText("An earlier message is being edited.");
  await expect(queue).toContainText(retry);
  await expect(queue).not.toContainText(login);
  await page.reload();
  await queue.getByRole("button", { name: "View progress for Ravi" }).press("Enter");
  const panel = page.getByRole("dialog", { name: "Details" });
  await expect(panel).toContainText(retry);
  await expect(panel).toContainText("Next check at");
  await expect(panel.getByRole("button", { name: "Carry on" })).toHaveCount(0);
  await expect(panel.getByRole("button", { name: "AI settings" })).toHaveCount(0);
  await panel.getByRole("button", { name: "Stop", exact: true }).press("Enter");
  const read = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
  await expect.poll(async () => (await read(ids[1]!)).state).toBe("stopped");
  expect((await read(ids[0]!)).state).toBe("waiting");
  await expect(panel.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
});

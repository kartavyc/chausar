import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type { Page } from "@playwright/test";
import type { Conversation, Message, Receipt, Run } from "../../src/contracts";
import { computers } from "./computers";
import { test, expect, KEYS } from "./fixtures";
import { listenLocal } from "./loopback";

async function studio(page: Page, host: string, action: "Start a chat" | "Open latest chat") {
  await page.goto("http://tauri.localhost/chat/new");
  const header = page.getByRole("button", { name: /All computers/ });
  await expect(header).toBeVisible();
  await header.click();
  const remote = page.getByRole("region", { name: host, exact: true });
  await remote.getByRole("button", { name: host, exact: true }).click();
  await remote.getByRole("button", { name: action + " with Studio" }).click();
  await expect(header).toContainText(host);
}

test("a remote chat continues with the desktop off and reuses the confirmed result after a worker crash", async ({
  page,
  context,
  fresh: app,
  second: worker,
}, info) => {
  // A killed job can still hold its 30 second lease at startup.
  test.setTimeout(90_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const { host, here, there, remoteAgent } = await computers(page, app, worker, "member");
  const prompt = "Register sample card 27 in the studio log.";
  const key = "card-27";
  const body = { card: 27 };
  const hits: { method?: string; path?: string; key?: string; data: string; reference: string }[] = [];
  // Count every request, even with the same key. Only this service knows the new reference.
  const log = createServer(async (req, res) => {
    const reference = randomUUID();
    const hit = {
      method: req.method,
      path: req.url,
      key: String(req.headers["idempotency-key"]),
      data: "",
      reference,
    };
    hits.push(hit);
    for await (const chunk of req) hit.data += chunk;
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ reference }));
  });
  const port = await listenLocal(log, 0);
  const closed = Promise.withResolvers<void>();
  const crashed = Promise.withResolvers<void>();
  try {
    const url = `http://127.0.0.1:${port}/log`;
    await worker.call("settings.set", { key: "workflows.http_private_hosts", value: ["127.0.0.1"] });
    await worker.call(
      "permissions.save",
      {
        policy: {
          title: "Register sample cards in the local log",
          rule: "allow",
          scope: {
            tools: ["workflows.http"],
            effects: ["send"],
            agent_ids: [remoteAgent.id],
            recipients: ["127.0.0.1"],
          },
          // Permit the retry too, so the limit cannot hide a duplicate.
          limits: { count_per_day: 2 },
        },
      },
      there,
    );
    let requests = 0;
    const outputs: unknown[] = [];
    worker.ai.turns.push({
      when: prompt,
      steps: [
        async () => {
          requests++;
          await closed.promise;
          // Deliberately ask for the identical action on the recovered turn.
          return { tool: { name: "workflows.http", input: { method: "POST", url, body, key } } };
        },
        async ([output]) => {
          outputs.push(output);
          await crashed.promise;
          const reference = /"reference":\s*"([a-f0-9-]+)"/.exec(String(output))?.[1];
          return { text: "Studio log reference " + reference };
        },
      ],
    });
    await studio(page, host, "Start a chat");
    const chats = () => worker.call("conversations.list", {}, there) as Promise<Conversation[]>;
    const initial = await chats();
    expect(initial).toHaveLength(1);
    const conversation_id = initial[0]!.id;
    const runs = () => worker.call("runs.list", { conversation_id }, there) as Promise<Run[]>;
    const receipts = () => worker.call("receipts.list", {}, there) as Promise<Receipt[]>;
    const input = page.getByRole("textbox", { name: /Message Studio/ });
    await input.fill(prompt);
    await input.press("Enter");
    await expect.poll(() => requests).toBe(1);
    const started = await runs();
    expect(started).toMatchObject([{ state: "working", agent_id: remoteAgent.id, conversation_id }]);
    const run = started[0]!;
    await page.close();
    await app.kill();
    expect(hits).toEqual([]);
    closed.resolve();
    await expect.poll(() => outputs.length).toBe(1);
    expect(hits).toMatchObject([{ method: "POST", path: "/log", key, data: JSON.stringify(body) }]);
    const { reference } = hits[0]!;
    const saved = await receipts();
    expect(saved).toMatchObject([
      {
        state: "confirmed",
        tool: "workflows.http",
        key: "http:" + key,
        attempts: 1,
        run_id: run.id,
        request: { method: "POST", url, body },
        response: { status: 200, body: { reference } },
      },
    ]);
    expect(await runs()).toMatchObject([{ id: run.id, state: "working" }]);
    // There is still a provider request outstanding. Only the tool has finished.
    worker.ai.asked = [];
    await worker.kill();
    crashed.resolve();
    await worker.restart();
    await expect.poll(runs, { timeout: 50_000 }).toMatchObject([{ id: run.id, state: "done" }]);
    expect(requests).toBe(2);
    expect(outputs).toEqual([expect.stringContaining(reference), expect.stringContaining(reference)]);
    const resumed = JSON.stringify(worker.ai.asked[0]?.input);
    expect(resumed).toContain("Already finished, do not repeat");
    expect(resumed).toContain("workflows.http");
    const answer = "Studio log reference " + reference;
    await app.restart();
    const reopened = await context.newPage();
    await studio(reopened, host, "Open latest chat");
    expect(new URL(reopened.url()).pathname).toBe("/chat/" + conversation_id);
    await expect(reopened.getByRole("article", { name: "You said" })).toContainText(prompt);
    const replies = reopened.getByRole("article", { name: "Studio said" });
    await expect(replies.getByText("Stopped here", { exact: true })).toBeVisible();
    await expect(replies.getByText(answer, { exact: true })).toBeVisible();
    await reopened.screenshot({ path: info.outputPath("recovered.png") });
    expect((await chats()).map((c) => c.id)).toEqual([conversation_id]);
    const messages = (await worker.call("messages.list", { conversation_id }, there)) as Message[];
    expect(messages.filter((m) => m.parts.some((p) => p.type === "text" && p.text === answer))).toMatchObject(
      [{ run_id: run.id, state: "complete" }],
    );
    const completed = await runs();
    expect(completed).toMatchObject([{ id: run.id, state: "done", result: answer }]);
    expect(completed[0]!.turn).toBeGreaterThan(run.turn);
    expect(await receipts()).toEqual(saved);
    expect(hits).toHaveLength(1);
    expect(await app.call("conversations.list", {}, here)).toEqual([]);
    expect(await app.call("receipts.list", {}, here)).toEqual([]);
  } finally {
    closed.resolve();
    crashed.resolve();
    await new Promise<void>((done) => {
      log.close(() => done());
      log.closeAllConnections();
    });
  }
});

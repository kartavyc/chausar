import { createServer } from "node:http";
import type { Conversation, McpServer } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

const threadId = "thread-fixture";
const environmentId = "env-fixture";
const runId = "run-fixture";
const text = { type: "string" };
const number = { type: "integer" };

// Only the external MCP boundary is synthetic; chat and tool calls use the real engine.
async function t3() {
  const calls: { name: string; arguments: Record<string, unknown> }[] = [];
  let state = "completed";
  const tools = [
    {
      name: "t3_thread_read",
      description: "Read a thread status",
      inputSchema: {
        type: "object",
        properties: {
          threadId: text,
          environmentId: text,
          limit: number,
          runLimit: number,
          maxCharsPerItem: number,
        },
        required: ["threadId", "environmentId"],
      },
    },
    {
      name: "t3_thread_send",
      description: "Queue a follow-up message",
      inputSchema: {
        type: "object",
        properties: { threadId: text, environmentId: text, message: text, mode: text, clientRequestId: text },
        required: ["threadId", "environmentId", "message", "mode", "clientRequestId"],
      },
    },
  ];
  const server = createServer(async (req, res) => {
    if (req.method !== "POST" || req.url !== "/mcp" || req.headers.authorization !== "Bearer local-fixture") {
      res.writeHead(403).end();
      return;
    }
    let body = "";
    for await (const chunk of req) body += chunk;
    const message = JSON.parse(body);
    if (message.id === undefined) return void res.writeHead(202).end();
    let result: object;
    if (message.method === "initialize") {
      result = {
        protocolVersion: message.params.protocolVersion,
        capabilities: { tools: {} },
        serverInfo: { name: "local", version: "1" },
      };
    } else if (message.method === "tools/list") {
      result = { tools };
    } else if (message.method === "tools/call") {
      const { _meta, ...call } = message.params;
      expect(_meta).toEqual({ progressToken: expect.any(Number) });
      calls.push(call);
      const structuredContent =
        message.params.name === "t3_thread_read"
          ? {
              thread: {
                threadId,
                environmentId,
                latestRunId: runId,
                activeRunId: state === "running" ? runId : null,
                status: state,
                pendingRequestCount: 0,
              },
              recentRuns: [{ runId, status: state }],
            }
          : { threadId, environmentId, runId: "run-followup", status: "queued" };
      result = { content: [{ type: "text", text: "Local task response" }], structuredContent };
    } else {
      res.writeHead(400).end();
      return;
    }
    res
      .writeHead(200, { "content-type": "application/json" })
      .end(JSON.stringify({ jsonrpc: "2.0", id: message.id, result }));
  });
  const port = await listenLocal(server, 0);
  return {
    url: `http://127.0.0.1:${port}/mcp`,
    calls,
    setState(value: string) {
      state = value;
    },
    close() {
      server.close();
      server.closeAllConnections();
    },
  };
}

test("a recorded T3 task requires review and refuses a stale follow-up", async ({ fresh: app, page }) => {
  const service = await t3();
  try {
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Coding task fixture");
    const parent = (await app.call(
      "mcp.add",
      { name: "T3 fixture", transport: { kind: "http", url: service.url } },
      ws,
    )) as McpServer;
    const account = (await app.call(
      "mcp.add_account",
      { id: parent.id, label: "Local", token: "local-fixture" },
      ws,
    )) as McpServer;
    const discovered = (await app.call("mcp.test", { id: account.id }, ws)) as McpServer;
    const read = discovered.tools.find((tool) => tool.name === "t3_thread_read")!;
    await app.call("mcp.classify", { id: account.id, tool: read.name, effect: "read" }, ws);
    await app.call("mcp.classify", { id: account.id, tool: "t3_thread_send", effect: "send" }, ws);
    const chat = (await app.call("conversations.create", { title: "Coding task" }, ws)) as Conversation;
    const prompt = "Check the coding task";
    const initial = { threadId, environmentId };
    app.ai.turns.push({
      when: prompt,
      steps: [
        () => ({ tool: { name: read.tool, input: initial } }),
        () => ({ text: "Task status recorded." }),
      ],
    });
    await app.call("messages.send", { conversation_id: chat.id, text: prompt }, ws);
    await app.open(page, "/chat/" + chat.id, ws);
    const card = page.getByRole("region", { name: "T3 Code task" });
    await expect(card).toBeVisible();
    await expect(card).toContainText("Recorded status · Done");
    await expect(card).toContainText(threadId);
    await expect(card).toContainText(environmentId);
    expect(service.calls).toEqual([{ name: "t3_thread_read", arguments: initial }]);

    const checked = { threadId, environmentId, limit: 1, runLimit: 50, maxCharsPerItem: 1 };
    await card.getByRole("button", { name: "Check status", exact: true }).click();
    await expect(card).toContainText("Last checked · Done");
    const draft = "Please add the test results.";
    await card.getByRole("textbox", { name: "Follow-up for this thread" }).fill(draft);
    await card.getByRole("button", { name: "Review follow-up" }).click();
    const dialog = page.getByRole("dialog", { name: "Send a follow-up to T3 Code?" });
    await expect(dialog).toContainText(draft);
    await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
    expect(service.calls).toEqual([
      { name: "t3_thread_read", arguments: initial },
      { name: "t3_thread_read", arguments: checked },
    ]);

    await card.getByRole("button", { name: "Review follow-up" }).click();
    service.setState("running");
    await dialog.getByRole("button", { name: "Send follow-up" }).click();
    await expect(card).toContainText("The task changed. Check its status before sending a follow-up.");
    expect(service.calls).toEqual([
      { name: "t3_thread_read", arguments: initial },
      { name: "t3_thread_read", arguments: checked },
      { name: "t3_thread_read", arguments: checked },
    ]);

    service.setState("completed");
    await card.getByRole("button", { name: "Check status", exact: true }).click();
    await expect(card).toContainText("Last checked · Done");
    await card.getByRole("button", { name: "Review follow-up" }).click();
    await dialog.getByRole("button", { name: "Send follow-up" }).click();
    await expect(card).toContainText("T3 Code accepted your follow-up.");
    await expect(card).toContainText("Last checked · Queued");
    expect(service.calls).toEqual([
      { name: "t3_thread_read", arguments: initial },
      ...Array.from({ length: 4 }, () => ({ name: "t3_thread_read", arguments: checked })),
      {
        name: "t3_thread_send",
        arguments: {
          threadId,
          environmentId,
          message: draft,
          mode: "queue",
          clientRequestId: "chausar-" + runId,
        },
      },
    ]);
  } finally {
    service.close();
  }
});

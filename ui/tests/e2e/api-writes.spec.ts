import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Approval, Conversation, McpServer, Receipt, RequestedTool } from "../../src/contracts";
import { type Stage, KEYS, expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const bridge = fileURLToPath(new URL("../../../apps/api-tools/bridge.mjs", import.meta.url));

async function installBridge(app: Stage, ws: string, name: string, config: object): Promise<McpServer> {
  const raw = JSON.stringify(config);
  // Keep the pinned inputs separate from changing workspace data.
  const dir = mkdtempSync(join(app.home, "chausar-" + name + "-"));
  const settings = join(dir, "settings.json");
  const path = join(dir, "import.json");
  writeFileSync(settings, raw);
  execFileSync(process.execPath, [
    bridge,
    "install",
    settings,
    path,
    createHash("sha256").update(raw).digest("hex"),
  ]);
  await app.call("mcp.import", { path, names: [name] }, ws);
  const [server] = (await app.call("mcp.list", {}, ws)) as McpServer[];
  return (await app.call("mcp.test", { id: server!.id }, ws)) as McpServer;
}

for (const kind of ["OpenAPI", "GraphQL"]) {
  test(
    kind + " changes require a decision and never retry an uncertain request",
    async ({ fresh: app, page }) => {
      const calls: unknown[] = [];
      const service = createServer(async (req, res) => {
        let body = "";
        for await (const chunk of req) body += chunk;
        calls.push([req.method, req.url, JSON.parse(body)]);
        // The service received the update. The caller cannot tell whether it stuck.
        res.writeHead(503, { "Content-Type": "application/json" });
        res.end('{"error":"private service note"}');
      });
      const port = await listenLocal(service, 0);
      try {
        const ws = await app.workspace("Inventory");
        await app.call("providers.connect", { id: "openai", key: KEYS.good });
        const name = "stock";
        const base = "http://127.0.0.1:" + port;
        const graph = kind === "GraphQL";
        const schema = { type: "integer" };
        const config = graph
          ? {
              name,
              endpoint: base + "/graphql",
              mutations: [
                { name: "revise", composite: false, args: [{ name: "count", declaration: "Int!", schema }] },
              ],
            }
          : {
              name,
              base,
              writes: [{ path: "/items", method: "PATCH", operationId: "revise" }],
              spec: {
                openapi: "3.1.0",
                paths: {
                  "/items": {
                    patch: {
                      operationId: "revise",
                      requestBody: {
                        content: {
                          "application/json": {
                            schema: {
                              type: "object",
                              properties: { count: schema },
                              required: ["count"],
                              additionalProperties: false,
                            },
                          },
                        },
                      },
                    },
                  },
                },
              },
            };
        const { id, tools } = await installBridge(app, ws, name, config);
        expect(tools).toMatchObject([{ effect: "send", hint: "destructive", name: "revise" }]);
        await app.call("mcp.classify", { id, tool: "revise", effect: "send" }, ws);
        const chat = (await app.call("conversations.create", { title: "Inventory" }, ws)) as Conversation;
        const agent_id = chat.agent_ids[0]!;
        await app.call("agents.update", { id: agent_id, autonomy: "suggest" }, ws);
        const choices = (await app.call("messages.tool_choices", { agent_id }, ws)) as RequestedTool[];
        const choice = choices.find((row) => row.server_id === id)!;
        const decisions = async () => (await app.call("approvals.list", {}, ws)) as Approval[];
        for (const count of [4, 7]) {
          const when = "Set inventory to " + count;
          const input = graph ? { count } : { body: { count } };
          let asked = false;
          app.ai.turns.push({
            when,
            steps: [
              () => {
                if (asked) return { text: "Already proposed" };
                asked = true;
                return { tool: { name: choice.tool, input } };
              },
              () => ({ text: "Awaiting review" }),
            ],
          });
          await app.call(
            "messages.send",
            { conversation_id: chat.id, text: when, requested_tool: choice },
            ws,
          );
          await expect
            .poll(async () => (await decisions()).filter((a) => a.state === "pending").map((a) => a.tool))
            .toEqual([choice.tool]);
          const pending = (await decisions()).find((a) => a.state === "pending")!;
          expect(pending.input).toMatchObject(input);
          await app.open(page, "/approvals", ws);
          const decline = count === 4;
          const button = page.getByRole("button", { name: decline ? "No" : "Send it", exact: true });
          await expect(button).toBeVisible();
          expect(calls).toEqual([]);
          await button.click();
          await expect
            .poll(async () => (await decisions()).find((a) => a.id === pending.id)?.state)
            .toBe(decline ? "declined" : "failed");
          if (decline) expect(calls).toEqual([]);
          else
            expect((await decisions()).find((a) => a.id === pending.id)?.result).toMatchObject({
              code: "uncertain",
            });
        }
        await page.reload();
        await expect(page.getByRole("main").first()).toBeVisible();
        expect(JSON.stringify(await decisions())).not.toContain("private service note");
        expect(calls).toEqual([
          graph
            ? [
                "POST",
                "/graphql",
                {
                  query: "mutation revise($count: Int!) { revise(count: $count) }",
                  operationName: "revise",
                  variables: { count: 7 },
                },
              ]
            : ["PATCH", "/items", { count: 7 }],
        ]);
      } finally {
        await closeLocal(service);
      }
    },
  );
}

test("OpenAPI multipart sends the exact form and file once after owner review", async ({
  fresh: app,
  page,
}) => {
  const calls: {
    method?: string;
    url?: string;
    contentType?: string;
    hasCredentials: boolean;
    body: Buffer;
  }[] = [];
  const service = createServer(async (req, res) => {
    const chunks: Buffer[] = [];
    for await (const chunk of req) chunks.push(chunk);
    calls.push({
      method: req.method,
      url: req.url,
      contentType: req.headers["content-type"],
      hasCredentials: Boolean(req.headers.authorization || req.headers.cookie),
      body: Buffer.concat(chunks),
    });
    res.writeHead(200, { "Content-Type": "application/json" }).end('{"ok":true}');
  });
  const port = await listenLocal(service, 0);
  try {
    const ws = await app.workspace("Sample uploads");
    await app.call("providers.connect", { id: "openai", base_url: app.ai.url, key: KEYS.good });
    const name = "attachments";
    const base = "http://127.0.0.1:" + port + "/v1";
    const route = "/items/{item}/attachments";
    const media = "multipart/form-data";
    const { id, tools } = await installBridge(app, ws, name, {
      name,
      base,
      writes: [{ path: route, method: "POST", operationId: "attach" }],
      spec: {
        openapi: "3.1.0",
        paths: {
          [route]: {
            post: {
              operationId: "attach",
              parameters: [{ in: "path", name: "item", required: true, schema: { type: "integer" } }],
              requestBody: {
                content: {
                  [media]: {
                    schema: {
                      type: "object",
                      properties: {
                        caption: { type: "string" },
                        attachment: { type: "string", format: "binary" },
                      },
                      required: ["caption", "attachment"],
                    },
                    encoding: { attachment: { contentType: "text/plain" } },
                  },
                },
              },
            },
          },
        },
      },
    });
    expect(tools).toMatchObject([
      {
        name: "attach",
        effect: "send",
        hint: "destructive",
        description: `WRITE · POST ${base}${route} · ${media}`,
      },
    ]);
    const tool = tools[0]!.tool;
    await app.call("mcp.classify", { id, tool: "attach", effect: "send" }, ws);
    const chat = (await app.call(
      "conversations.create",
      { title: "Review sample attachments" },
      ws,
    )) as Conversation;
    const agent_id = chat.agent_ids[0]!;
    await app.call("agents.update", { id: agent_id, autonomy: "suggest" }, ws);
    const choices = (await app.call("messages.tool_choices", { agent_id }, ws)) as RequestedTool[];
    const choice = choices.find((row) => row.server_id === id && row.tool === tool)!;
    const decisions = async () => (await app.call("approvals.list", {}, ws)) as Approval[];
    const attachmentFor = (item: number) => ({
      filename: `sample-${item}.txt`,
      media_type: "text/plain",
      text: `Units: ${item} चाय`,
    });
    const captionFor = (item: number) => `Sample inventory for item ${item}`;

    for (const item of [4, 7]) {
      const decline = item === 4;
      const when = `Propose an attachment for sample item ${item}`;
      const attachment = attachmentFor(item);
      const input = { item, caption: captionFor(item), attachment };
      let asked = false;
      app.ai.turns.push({
        when,
        steps: [
          () => {
            if (asked) return { text: "Already proposed" };
            asked = true;
            return { tool: { name: tool, input } };
          },
          () => ({ text: "Awaiting review" }),
        ],
      });
      await app.call("messages.send", { conversation_id: chat.id, text: when, requested_tool: choice }, ws);
      await expect
        .poll(async () => (await decisions()).filter((a) => a.state === "pending").map((a) => a.tool))
        .toEqual([tool]);
      const pending = (await decisions()).find((a) => a.state === "pending")!;
      expect(pending.effect).toBe("send");
      expect(pending.input).toEqual(input);
      expect(pending.facts.bound).toEqual(expect.any(String));

      await app.open(page, "/approvals", ws);
      const button = page.getByRole("button", { name: decline ? "No" : "Send it", exact: true });
      const review = page.getByRole("article").filter({ has: button }).getByRole("group", {
        name: "As written by whoever asks, not read by Chausar from your records",
      });
      const fileReview = `Filename: ${attachment.filename}\nMedia type: ${attachment.media_type}\nText: ${attachment.text}`;
      await expect(review.getByText("“Item”", { exact: true })).toBeVisible();
      await expect(review.getByText(String(item), { exact: true })).toBeVisible();
      await expect(review.getByText("“Caption”", { exact: true })).toBeVisible();
      await expect(review.getByText(input.caption, { exact: true })).toBeVisible();
      await expect(review.getByText("“Attachment”", { exact: true })).toBeVisible();
      await expect(review.getByText(fileReview, { exact: true })).toBeVisible();

      if (!decline) {
        const id = pending.id;
        const changed = "This has changed since you opened it";
        await expect(app.call("approvals.answer", { id, approve: true }, ws)).rejects.toThrow(changed);
        await expect(
          app.call(
            "approvals.answer",
            {
              id,
              approve: true,
              seen: pending.facts.bound,
              input: { ...input, attachment: { ...attachment, text: "Different file bytes" } },
            },
            ws,
          ),
        ).rejects.toThrow(changed);
        expect((await decisions()).find((a) => a.id === id)).toMatchObject({ state: "pending", input });
      }
      expect(calls).toEqual([]);
      await button.click();
      await expect
        .poll(async () => (await decisions()).find((a) => a.id === pending.id)?.state)
        .toBe(decline ? "declined" : "done");
      if (decline) expect(calls).toEqual([]);
    }

    await page.reload();
    await expect(page.getByRole("main").first()).toBeVisible();
    const receipts = (await app.call("receipts.list", {}, ws)) as Receipt[];
    expect(receipts.filter((r) => r.tool === tool)).toMatchObject([{ state: "confirmed", attempts: 1 }]);
    expect(calls).toHaveLength(1);
    const [request] = calls;
    expect(request).toMatchObject({
      method: "POST",
      url: "/v1/items/7/attachments",
      contentType: expect.stringMatching(/^multipart\/form-data; boundary=\S+$/),
      hasCredentials: false,
    });
    const form = await new Response(new Uint8Array(request!.body), {
      headers: { "Content-Type": request!.contentType! },
    }).formData();
    expect(Array.from(form.keys())).toEqual(["caption", "attachment"]);
    expect(form.get("caption")).toBe(captionFor(7));
    const file = form.get("attachment");
    expect(file).toBeInstanceOf(File);
    if (!(file instanceof File)) throw new Error("Expected a multipart file part");
    const approved = attachmentFor(7);
    expect({ filename: file.name, media_type: file.type }).toEqual({
      filename: approved.filename,
      media_type: approved.media_type,
    });
    expect(Buffer.from(await file.arrayBuffer())).toEqual(Buffer.from(approved.text));
  } finally {
    await closeLocal(service);
  }
});

test("OpenAPI DELETE needs the owner's decision on the exact item even with autonomous Send access", async ({
  fresh: app,
  page,
}) => {
  const calls: unknown[] = [];
  const service = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    calls.push([req.method, req.url, req.headers["content-type"], body]);
    if (req.url === "/v1/items/7") res.writeHead(204).end();
    else res.writeHead(503).end("private service note");
  });
  const port = await listenLocal(service, 0);
  try {
    const ws = await app.workspace("Sample inventory");
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const name = "inventory";
    const base = "http://127.0.0.1:" + port + "/v1";
    const route = "/items/{id}";
    const { id, tools } = await installBridge(app, ws, name, {
      name,
      base,
      deletes: [{ path: route, method: "DELETE", operationId: "remove" }],
      spec: {
        openapi: "3.1.0",
        paths: {
          [route]: {
            delete: {
              operationId: "remove",
              parameters: [{ in: "path", name: "id", required: true, schema: { type: "integer" } }],
            },
          },
        },
      },
    });
    const wire = "chausar_api_delete_remove";
    expect(tools).toMatchObject([{ name: wire, effect: "send", hint: "destructive" }]);
    const tool = tools[0]!.tool;
    // Even the owner cannot call it directly or smuggle in a confirmation.
    await expect(app.call(tool, { id: 7 }, ws)).rejects.toThrow("separate owner review");
    await expect(app.call(tool, { id: 7, _chausarReviewedDelete: base + "/items/7" }, ws)).rejects.toThrow();
    await app.call("mcp.classify", { id, tool: wire, effect: "read" }, ws);
    await expect(app.call(tool, { id: 7 }, ws)).rejects.toThrow();
    await app.call("mcp.classify", { id, tool: wire, effect: "send" }, ws);
    const chat = (await app.call("conversations.create", { title: "Review removals" }, ws)) as Conversation;
    const agent_id = chat.agent_ids[0]!;
    await app.call("agents.update", { id: agent_id, autonomy: "autonomous" }, ws);
    await app.call(
      "permissions.save",
      {
        policy: { title: "Inventory access", rule: "allow", scope: { tools: [tool], agent_ids: [agent_id] } },
      },
      ws,
    );
    const choices = (await app.call("messages.tool_choices", { agent_id }, ws)) as RequestedTool[];
    const choice = choices.find((row) => row.server_id === id)!;
    const decisions = async () => (await app.call("approvals.list", {}, ws)) as Approval[];
    for (const item of [4, 7, 9]) {
      const when = "Remove item " + item;
      let asked = false;
      app.ai.turns.push({
        when,
        steps: [
          () => {
            if (asked) return { text: "Already proposed" };
            asked = true;
            return { tool: { name: tool, input: { id: item } } };
          },
          () => ({ text: "Awaiting review" }),
        ],
      });
      await app.call("messages.send", { conversation_id: chat.id, text: when, requested_tool: choice }, ws);
      await expect
        .poll(async () => (await decisions()).filter((a) => a.state === "pending").map((a) => a.tool))
        .toEqual([tool]);
      const pending = (await decisions()).find((a) => a.state === "pending")!;
      expect(pending).toMatchObject({ effect: "admin", input: { id: item } });
      const hi = item === 9;
      if (hi)
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
      await app.open(page, "/approvals", ws);
      await expect(page.getByText(base + "/items/" + item, { exact: true })).toBeVisible();
      await expect(
        page.getByText(hi ? /DELETE से डेटा हमेशा/ : /DELETE may permanently remove data/),
      ).toBeVisible();
      expect(calls).toHaveLength(hi ? 1 : 0);
      if (item === 4) {
        await expect(
          app.call(
            "approvals.answer",
            { id: pending.id, approve: true, seen: pending.facts.bound, remember: "tool" },
            ws,
          ),
        ).rejects.toThrow();
      }
      await page
        .getByRole("button", { name: item === 4 ? "No" : hi ? "अनुमति दें" : "Allow this", exact: true })
        .click();
      await expect
        .poll(async () => (await decisions()).find((a) => a.id === pending.id)?.state)
        .toBe(item === 4 ? "declined" : item === 7 ? "done" : "failed");
      if (hi)
        expect((await decisions()).find((a) => a.id === pending.id)?.result).toMatchObject({
          code: "uncertain",
        });
    }
    await page.reload();
    await expect(page.getByRole("main").first()).toBeVisible();
    const receipts = (await app.call("receipts.list", {}, ws)) as {
      tool: string;
      state: string;
      attempts: number;
    }[];
    expect(
      receipts
        .filter((r) => r.tool === tool)
        .map((r) => [r.state, r.attempts])
        .sort(),
    ).toEqual([
      ["confirmed", 1],
      ["uncertain", 1],
    ]);
    expect(JSON.stringify(await decisions())).not.toContain("private service note");
    expect(calls).toEqual([
      ["DELETE", "/v1/items/7", undefined, ""],
      ["DELETE", "/v1/items/9", undefined, ""],
    ]);
  } finally {
    await closeLocal(service);
  }
});

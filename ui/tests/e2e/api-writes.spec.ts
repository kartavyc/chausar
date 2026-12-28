import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Approval, Conversation, McpServer, RequestedTool } from "../../src/contracts";
import { KEYS, expect, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const bridge = fileURLToPath(new URL("../../../apps/api-tools/bridge.mjs", import.meta.url));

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
        const raw = JSON.stringify(config);
        // Setup keeps the pinned program inputs separate from changing workspace data.
        const dir = mkdtempSync(join(app.home, "chausar-stock-"));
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
        const id = server!.id;
        const tested = (await app.call("mcp.test", { id }, ws)) as McpServer;
        expect(tested.tools).toMatchObject([{ effect: "send", hint: "destructive", name: "revise" }]);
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

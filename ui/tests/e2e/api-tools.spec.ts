import { test, expect } from "./fixtures";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { McpServer } from "../../src/contracts";

const bridge = fileURLToPath(new URL("../../../apps/api-tools/bridge.mjs", import.meta.url));
test("only selected OpenAPI operations and saved GraphQL queries are offered to agents", async ({
  fresh: app,
}) => {
  const ws = await app.workspace("Stock");
  const calls: string[] = [];
  const service = createServer(async (req, res) => {
    let payload = "";
    for await (const chunk of req) payload += chunk;
    calls.push(req.method + " " + req.url + " " + payload);
    res.setHeader("Content-Type", "application/json");
    res.end(JSON.stringify({ data: { inventory: 9 } }));
  });
  await new Promise<void>((resolve) => service.listen(0, "127.0.0.1", resolve));
  try {
    const address = service.address();
    if (!address || typeof address === "string") throw Error("No port");
    const base = "http://127.0.0.1:" + address.port;
    const connect = async (name: string, config: object) => {
      const path = join(app.home, name + ".json"),
        dest = path + ".import";
      writeFileSync(path, JSON.stringify({ name, ...config }));
      execFileSync(process.execPath, [bridge, "install", path, dest]);
      const settings = JSON.parse(readFileSync(dest, "utf8")).mcpServers[name];
      const list = async () => (await app.call("mcp.list", {}, ws)) as McpServer[];
      await app.call("mcp.import", { path: dest, preview: true }, ws);
      expect((await list()).some((x) => x.name === name)).toBe(false);
      await app.call("mcp.import", { path: dest, names: [name] }, ws);
      const id = (await list()).find((x) => x.name === name)?.id;
      expect(id).toBeTruthy();
      const original = readFileSync(path);
      writeFileSync(path, JSON.stringify({ name, ...config, changed: true }));
      expect(() =>
        execFileSync(settings.command, settings.args, { input: "", stdio: "pipe", timeout: 5000 }),
      ).toThrow(/Settings changed/);
      writeFileSync(path, original);
      const tested = (await app.call("mcp.test", { id }, ws)) as McpServer;
      expect(tested.state, tested.last_error ?? "connection").toEqual("ready");
      expect(tested.tools).toHaveLength(1);
      const tool = tested.tools[0]!.tool;
      await app.call("mcp.classify", { id, tool, effect: "fetch" }, ws);
      return async (input: object) => app.call("tools.call", { name: tool, input }, ws);
    };
    const get = await connect("parts", {
      base: base + "/v1",
      allow: ["lookup"],
      spec: {
        openapi: "3.1.0",
        paths: {
          "/stores/{shop}": {
            get: {
              operationId: "lookup",
              parameters: [
                { name: "shop", in: "path", required: true, schema: { type: "string" } },
                { name: "label", in: "query", schema: { type: "string" } },
              ],
            },
          },
          "/private": { get: { operationId: "private" } },
          "/other": { post: { operationId: "write" } },
        },
      },
    });
    expect(JSON.stringify(await get({ shop: "Mum", label: "desk & lamp" }))).toContain("inventory");
    await get({ shop: "../other" }).catch(() => undefined);
    await get({ shop: "Mum", url: "http://127.0.0.1" }).catch(() => undefined);
    const query = "query Stock($count: Int!) { inventory(count: $count) }";
    const graph = await connect("counts", {
      endpoint: base + "/query",
      queries: [{ name: "Stock", query, variables: { count: "integer" }, required: ["count"] }],
    });
    expect(JSON.stringify(await graph({ count: 3 }))).toContain("inventory");
    await graph({ count: "three" }).catch(() => undefined);
    expect(calls).toEqual([
      "GET /v1/stores/Mum?label=desk+%26+lamp ",
      "POST /query " + JSON.stringify({ query, operationName: "Stock", variables: { count: 3 } }),
    ]);
    // Owner removal shuts down both programs. A new business and an existing
    // business must remain usable after both services have gone away.
    const servers = (await app.call("mcp.list", {}, ws)) as McpServer[];
    for (const server of servers) await app.call("mcp.remove", { id: server.id }, ws);
    expect(await app.call("mcp.list", {}, ws)).toEqual([]);
    const follow = await app.workspace("New shop", { gemini: true });
    expect(await app.call("mcp.list", {}, follow)).toEqual([]);
    expect(await app.call("mcp.list", {}, ws)).toEqual([]);
  } finally {
    service.close();
  }
});

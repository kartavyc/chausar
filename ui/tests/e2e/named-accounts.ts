import { createServer } from "node:http";
import { once } from "node:events";

/** A local tool with two independently identified accounts. */
export async function namedAccounts(
  tool: { name: string; description: string; inputSchema: object } = {
    name: "lookup",
    description: "Look up a word",
    inputSchema: { type: "object", properties: {} },
  },
) {
  const received: unknown[] = [];
  const seen: string[] = [];
  const calls: string[] = [];
  const revoked = new Set<string>();
  const server = createServer(async (req, res) => {
    if (req.method !== "POST") {
      res.writeHead(405).end();
      return;
    }
    const bearer = req.headers.authorization ?? "";
    seen.push(bearer);
    if (!["Bearer local-first", "Bearer local-second"].includes(bearer)) {
      res.writeHead(401).end();
      return;
    }
    if (revoked.has(bearer)) {
      res.writeHead(401, { "www-authenticate": 'Bearer error="invalid_token"' }).end();
      return;
    }
    let body = "";
    for await (const chunk of req) body += chunk;
    const message = JSON.parse(body);
    if (message.id === undefined) {
      res.writeHead(202).end();
      return;
    }
    if (message.method === "tools/call") {
      calls.push(bearer);
      received.push(message.params);
    }
    const result =
      message.method === "initialize"
        ? {
            protocolVersion: message.params.protocolVersion,
            capabilities: { tools: {} },
            serverInfo: { name: "local", version: "1" },
          }
        : message.method === "tools/list"
          ? {
              tools: [tool],
            }
          : message.method === "tools/call"
            ? { content: [{ type: "text", text: "A match in your notes" }] }
            : {};
    res
      .writeHead(200, { "content-type": "application/json" })
      .end(JSON.stringify({ jsonrpc: "2.0", id: message.id, result }));
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const address = server.address();
  if (!address || typeof address === "string") throw Error("Missing local test server");
  const url = "http://127.0.0.1:" + address.port + "/mcp";

  return { server, seen, calls, received, url, revoked };
}

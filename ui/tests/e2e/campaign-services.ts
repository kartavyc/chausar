import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { engineBinary } from "./engine";
import { listenLocal } from "./loopback";

// A pan across original geometric prints and a single reference frame from that footage.
// The local queue delivers a new framed print. No stock assets, people or remote files.
export function prints(clip: string) {
  const bundled = join(dirname(engineBinary()), process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg");
  const local = fileURLToPath(new URL("../../../tools-local/ffmpeg/bin/ffmpeg", import.meta.url));
  const ffmpeg = process.env.CHAUSAR_FFMPEG ?? [bundled, local].find(existsSync) ?? "ffmpeg";
  const run = (...args: string[]) =>
    execFileSync(ffmpeg, ["-nostdin", "-loglevel", "error", ...args], { timeout: 10000 });
  run(
    "-f",
    "lavfi",
    "-i",
    [
      "color=c=0xf9e4b5:s=640x480:d=2",
      "drawbox=45:40:250:400:0x17464a:fill",
      "drawbox=110:90:120:300:0xf29a56:fill",
      "drawbox=345:40:250:400:0xf29a56:fill",
      "drawbox=395:95:150:290:0x17464a:fill",
      "crop=384:480:128*t:0",
    ].join(","),
    "-c:v",
    "mpeg4",
    clip,
  );
  const frame = (filter: string) =>
    run("-i", clip, "-vf", filter, "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-");
  return {
    footage: readFileSync(clip),
    reference: frame("null"),
    print: frame("hflip,drawbox=8:8:368:464:0x17464a:8"),
  };
}

// Only the external boundaries are simulated. The MCP tool is discovered by name and
// schema, as for the Atria catalogue entry. Its sample ads are fictional research data.
export async function campaignServices(print: Buffer) {
  const ads = [
    { Source: "https://ads.example.invalid/prints/41", Hook: "Frame the warm shapes in teal" },
    { Source: "https://ads.example.invalid/prints/72", Hook: "Stack three small prints" },
  ];
  const tool = {
    name: "search_ads",
    description: "Search the creative library for ad references",
    inputSchema: { type: "object", properties: { query: { type: "string" } }, required: ["query"] },
  };
  const searches: unknown[] = [];
  const requests: string[] = [];
  const orders: unknown[] = [];
  const token = "fixture:" + randomUUID();
  const job = "print-" + randomUUID();
  const charge = { currency: "USD", minor: 17 };
  const model = "higgsfield-ai/soul/standard";
  const probe = "GET /requests/00000000-0000-4000-8000-000000000000/status";
  const status = "GET /requests/" + job + "/status";
  const server = createServer(async (req, res) => {
    let body = "";
    for await (const chunk of req) body += chunk;
    const path = req.method + " " + req.url;
    const json = (code: number, data: object) =>
      res.writeHead(code, { "content-type": "application/json" }).end(JSON.stringify(data));
    if (path === "POST /mcp") {
      const { id, method, params } = JSON.parse(body);
      if (id === undefined) return res.writeHead(202).end();
      const reply = (result: object) => json(200, { jsonrpc: "2.0", id, result });
      if (method === "initialize")
        return reply({
          protocolVersion: params.protocolVersion,
          capabilities: { tools: {} },
          serverInfo: { name: "Atria", version: "fixture" },
        });
      if (method === "tools/list") return reply({ tools: [tool] });
      if (method === "tools/call") {
        searches.push(params);
        if (params.name === tool.name && params.arguments.query === "geometric prints")
          return reply({
            content: [{ type: "text", text: "Two print references" }],
            structuredContent: { ads },
          });
      }
      return json(400, { error: "Unexpected tool request" });
    }
    requests.push(path);
    if (path === "GET /print.png" && !req.headers.authorization && orders.length === 1)
      return res.writeHead(200, { "content-type": "image/png" }).end(print);
    if (req.headers.authorization !== "Key " + token) return json(401, {});
    if (path === probe) return json(404, { detail: "No such request" });
    if (path === "POST /" + model) {
      orders.push({ key: req.headers["idempotency-key"], body: JSON.parse(body) });
      return json(200, { request_id: job });
    }
    if (path === status && orders.length === 1)
      return json(200, {
        request_id: job,
        status: "completed",
        images: [{ url: base + "/print.png" }],
        actual_cost: charge,
      });
    return json(400, { error: "Unexpected generation request" });
  });
  const base = "http://127.0.0.1:" + (await listenLocal(server, 0));
  return {
    base,
    token,
    job,
    charge,
    model,
    probe,
    status,
    searches,
    requests,
    orders,
    close() {
      server.close();
      server.closeAllConnections();
    },
  };
}

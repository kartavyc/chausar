import { createServer } from "node:http";
import { KEYS, expect, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";
import { png } from "./pictures";

/** An order stays in progress until the test says how it ends. Every order it was sent is kept. */
export async function falStandIn() {
  const orders: string[] = [];
  let end: "COMPLETED" | "FAILED" | null = null;
  let url = "";
  const server = createServer(async (q, r) => {
    let body = "";
    for await (const d of q) body += String(d);
    const say = (status: number, out: object) => {
      r.writeHead(status, { "content-type": "application/json" });
      r.end(JSON.stringify(out));
    };
    const path = new URL(q.url ?? "/", url).pathname;
    if (path === "/out.png") {
      r.writeHead(200, { "content-type": "image/png" });
      return r.end(Buffer.from(png(64, 64, 40), "base64"));
    }
    if (q.headers.authorization !== "Key fictional-key") return say(401, { detail: "Invalid key" });
    if (q.method === "POST") {
      const id = `order-${orders.push((JSON.parse(body) as { prompt: string }).prompt)}`;
      return say(200, {
        request_id: id,
        status_url: `${url}/jobs/${id}/status`,
        response_url: `${url}/jobs/${id}`,
      });
    }
    // The free key check asks about a request that does not exist.
    if (path.includes("/requests/")) return say(404, { detail: "Request not found" });
    if (path.endsWith("/status")) return say(200, { status: end ?? "IN_PROGRESS" });
    return say(200, {
      actual_cost: { minor: 2, currency: "USD" },
      images: [{ url: `${url}/out.png` }],
    });
  });
  url = `http://127.0.0.1:${await listenLocal(server, 0)}`;
  return {
    url,
    orders,
    finish: (how: "COMPLETED" | "FAILED") => (end = how),
    async stop() {
      server.closeAllConnections();
      await new Promise<void>((done) => server.close(() => done()));
    },
  };
}

export async function studio(app: Stage, base: string) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Gulmohar Studio");
  // The probe and the paid adapter each have their own address setting.
  const key = "content.provider.fal.base_url";
  await app.call("settings.set", { key, value: base });
  expect(await app.call("settings.get", { key })).toBe(base);
  const { connection_id } = (await app.call(
    "connections.start",
    { connector: "fal", config: { base_url: base } },
    ws,
  )) as { connection_id: string };
  await app.call("connections.finish", { connection_id, values: { token: "fictional-key" } }, ws);
  return ws;
}

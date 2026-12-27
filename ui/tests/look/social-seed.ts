/**
 * Posts with something in them, for the pictures and the test: a stand-in for Meta's Graph API served
 * here (nothing leaves this computer), a Facebook Page for an invented client, and a few posts.
 * Instagram has no account here, so its post is on the list to post by hand.
 */
import { type Server, createServer } from "node:http";

type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
export const TOKEN = "stand-in-page-token";

export async function metaStandIn(): Promise<{
  url: string;
  server: Server;
  posts: string[];
  wait: { on: boolean };
}> {
  const posts: string[] = [];
  const wait = { on: false };
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const url = new URL(req.url ?? "/", "http://x");
      const json = (o: unknown, status = 200) => {
        res.statusCode = status;
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify(o));
      };
      const token = url.searchParams.get("access_token") ?? new URLSearchParams(body).get("access_token");
      if (req.method === "GET") {
        if (token !== TOKEN)
          return json({ error: { message: "Invalid OAuth access token", code: 190 } }, 401);
        const id = url.pathname.split("/")[1];
        if (url.pathname.split("/").length > 2)
          return json({
            data: posts.map((p, i) => ({
              id: `PAGE1_${i}`,
              message: p,
              permalink_url: `https://www.example.test/p/${i}`,
            })),
          });
        return json({ id, name: "Mehta Homes", permalink: `https://www.example.test/${id}` });
      }
      posts.push(new URLSearchParams(body).get("message") ?? "(picture)");
      if (wait.on) return; // the answer never comes
      json({ id: `PAGE1_${posts.length}`, post_id: `PAGE1_${posts.length}` });
    });
  });
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  const addr = server.address();
  return { url: `http://127.0.0.1:${typeof addr === "object" && addr ? addr.port : 0}`, server, posts, wait };
}

/** A client, a Facebook Page of theirs, and posts in each state. `stop` closes the stand-in. */
export async function seedPosts(call: Call, ws: string) {
  const fake = await metaStandIn();
  const client = (await call(
    "objects.create",
    { type: "customer", fields: { name: "Mehta Homes" } },
    ws,
  )) as { id: string };
  const step = (await call(
    "connections.start",
    { connector: "facebook_page", config: { base_url: fake.url, timeout_seconds: 2 } },
    ws,
  )) as { connection_id: string };
  await call(
    "connections.finish",
    { connection_id: step.connection_id, values: { token: TOKEN, page_id: "PAGE1" } },
    ws,
  );
  const base = Date.now();
  // Keep both future posts in the displayed month even in the last four days.
  // Test workspaces use Asia/Kolkata, regardless of the test runner's timezone.
  const india = 5.5 * HOUR;
  const now = new Date(base + india);
  const nextMonth = Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1) - india;
  const interval = Math.min(2 * DAY, Math.floor((nextMonth - base) / 3));
  const make = (text: string, at: number, extra: Record<string, unknown> = {}) =>
    call(
      "social.schedule",
      {
        channel: "facebook_page",
        connection_id: step.connection_id,
        about_id: client.id,
        text,
        due_at: at,
        ...extra,
      },
      ws,
    ) as Promise<{ id: string }>;
  const a = await make("Two flats left in Koregaon Park. Walk-throughs this weekend.", base + interval);
  const b = await make("Our site team on a Tuesday, with the new tiles going in.", base + 2 * interval);
  const byHand = (await call(
    "social.schedule",
    { channel: "instagram", text: "New listing in Baner. Link in the bio.", due_at: base },
    ws,
  )) as { id: string };
  return {
    client: client.id,
    connection: step.connection_id,
    a: a.id,
    b: b.id,
    byHand: byHand.id,
    fake,
    stop: () => fake.server.close(),
  };
}

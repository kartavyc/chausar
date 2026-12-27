/**
 * Servers with something to show, for the pictures: this engine paired with itself (it answers, and
 * its workspaces are what runs there), a stand-in that runs an older version, and one that stopped
 * answering. The stand-ins are served here; nothing leaves this computer.
 */
import { type Server, createServer } from "node:http";
import type { AddressInfo } from "node:net";

type Call = (op: string, input?: unknown, workspace?: string) => Promise<unknown>;

function standIn(version: string): Promise<{ url: string; server: Server }> {
  const server = createServer((req, res) => {
    res.setHeader("content-type", "application/json");
    if (req.url === "/health") res.end(JSON.stringify({ ok: true, version }));
    else if (req.url === "/api/pair") res.end(JSON.stringify({ ok: { token: "invented-token" } }));
    else res.end(JSON.stringify({ error: { code: "unavailable", message: "A stand-in." } }));
  });
  return new Promise((done) =>
    server.listen(0, "127.0.0.1", () =>
      done({ url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`, server }),
    ),
  );
}

export async function seedServers(call: Call, self: string): Promise<{ stop: () => void }> {
  const { code } = (await call("devices.pair_start", { role: "owner" })) as { code: string };
  await call("servers.add", { name: "Home server", url: self, code });
  const older = await standIn("0.3.0");
  await call("servers.add", { name: "Office laptop", url: older.url, code: "invented" });
  const gone = await standIn("0.0.0");
  const { id } = (await call("servers.add", {
    name: "Rented server in Mumbai",
    url: gone.url,
    code: "invented",
  })) as {
    id: string;
  };
  gone.server.close();
  gone.server.closeAllConnections();
  await call("servers.health", { id }).catch(() => {});
  return { stop: () => older.server.close() };
}

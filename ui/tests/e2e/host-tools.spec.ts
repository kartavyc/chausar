import { test, expect } from "./fixtures";
import type { McpServer } from "../../src/contracts";
import { fileURLToPath } from "node:url";

test("a second business can get only reviewed list fields and loses access after revocation", async ({
  fresh: app,
}) => {
  const host = await app.workspace("Source");
  const guest = await app.workspace("Peer");
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [host],
    name: "Chausar host tools",
  })) as { code: string };
  const command = fileURLToPath(new URL("../../../apps/host-tools/host.mjs", import.meta.url));
  const port = new URL(app.url).port;
  const { id } = (await app.call(
    "mcp.add",
    {
      name: "Business host",
      transport: {
        kind: "stdio",
        command: process.execPath,
        args: [command],
        env: {
          CHAUSAR_HOST_PORT: port,
          CHAUSAR_PAIR_CODE: code,
          CHAUSAR_HOST_LISTS: "agents,dashboards,routines,tasks,workflows",
        },
      },
    },
    guest,
  )) as McpServer;
  const peer = (await app.call("mcp.test", { id }, guest)) as McpServer;
  expect(peer.tools.length).toBe(5);
  expect(JSON.stringify(peer)).not.toContain(code);
  const find = peer.tools.find((t) => t.name === "list_agents")!;
  const get = (name: string, input = {}) => app.call("tools.call", { name, input }, guest);
  // The pairing code is single-use. Complete review before the first read.
  // Changing classifications on a used connection deliberately retires it.
  for (const tool of peer.tools) {
    await app.call("mcp.classify", { id, tool: tool.tool, effect: "fetch" }, guest);
  }
  for (const tool of peer.tools) {
    const text = JSON.stringify(await get(tool.tool));
    expect(text, tool.name).toContain("rows");
    expect(text).not.toContain("instructions");
  }
  await expect(get(find.tool, { url: "anything" })).rejects.toThrow();
  const devices = (await app.call("devices.list", {})) as { id: string; name: string }[];
  const paired = devices.find((d) => d.name === "Chausar host tools");
  expect(paired).toBeTruthy();
  await app.call("devices.revoke", { id: paired!.id });
  await expect(get(find.tool)).rejects.toThrow();
});

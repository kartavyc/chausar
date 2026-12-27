import { createRequire } from "node:module";
import { test, expect } from "./fixtures";
import type { Agent, Message, Workspace } from "../../src/contracts";

type Client = {
  pair: (code: string) => Promise<{ token: string; device_id: string }>;
  spaces: () => Promise<Workspace[]>;
  agents: (ws: string) => Promise<Agent[]>;
  create: (ws: string, agent: string) => Promise<{ id: string }>;
  send: (ws: string, id: string, question: string, note: string) => Promise<unknown>;
  history: (ws: string, id: string) => Promise<Message[]>;
};
const { client } = createRequire(import.meta.url)("../../../apps/obsidian/client.js") as {
  client: (port: number, token?: string) => Client;
};

test("Obsidian shares a chosen passage and receives a reply within one paired business", async ({ app }) => {
  const ws = await app.workspace("Notebook");
  const other = await app.workspace("Other");
  const port = Number(new URL(app.url).port);
  const { code } = (await app.call("devices.pair_start", {
    name: "Obsidian",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const { token, device_id } = await client(port).pair(code);
  const api = client(port, token);
  expect((await api.spaces()).map((w) => w.id)).toEqual([ws]);
  await expect(api.agents(other)).rejects.toThrow();
  await api.agents(ws);
  const { id } = await api.create(ws, "");
  const excerpt = 'Selected passage only. "Hello".';
  await api.send(ws, id, "What does this say?", excerpt);
  const history = () => api.history(ws, id);
  await expect
    .poll(
      async () =>
        (await history()).some(
          (m) => m.sender.kind === "agent" && m.parts.some((p) => p.type === "text" && p.text.length > 0),
        ),
      { timeout: 15000 },
    )
    .toBe(true);
  const contents = (await history()).flatMap((m) => m.parts.map((p) => (p.type === "text" ? p.text : "")));
  expect(contents.some((t) => t.includes(JSON.stringify({ note: excerpt })))).toBe(true);
  expect(() => api.send(ws, id, "Question", "x".repeat(33000))).toThrow(/shorter/);
  await app.call("devices.revoke", { id: device_id });
  await expect(history()).rejects.toThrow();
});

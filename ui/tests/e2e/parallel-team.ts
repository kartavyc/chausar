import { createServer, type ServerResponse } from "node:http";
import type { Page } from "@playwright/test";
import type { Agent, ChannelSettings, Conversation, Message, Provider, Run } from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";

// Two distinct local providers. Each leaves the outline open after a
// visible delta, so the test decides when the models can finish, in either order.
function provider(name: string) {
  const requests: string[][] = [];
  let stream: ServerResponse;
  let correction: "reject" | "disconnect" | "interrupt" | undefined;
  const chunk = (delta: object, done = false) =>
    "data: " +
    JSON.stringify({
      model: name,
      choices: [{ index: 0, delta, finish_reason: done ? "stop" : null }],
    }) +
    "\n\n" +
    (done ? "data: [DONE]\n\n" : "");
  return {
    name,
    requests,
    onCorrection(outcome: "reject" | "disconnect" | "interrupt") {
      correction = outcome;
    },
    closed() {
      return stream.destroyed;
    },
    respond(messages: { role: string; content: string }[], out: ServerResponse) {
      const users = messages.filter((m) => m.role === "user").map((m) => m.content);
      if (correction && requests.length === 1) {
        requests.push(users);
        if (correction === "reject") {
          return out
            .writeHead(400, { "content-type": "application/json" })
            .end(JSON.stringify({ error: { message: "Correction refused", type: "invalid_request_error" } }));
        }
        if (correction === "disconnect") {
          out.destroy();
          return;
        }
        // Keep the corrected HTTP request open until the engine is killed.
        return;
      }
      out.writeHead(200, { "content-type": "text/event-stream" });
      if (users.at(-1)?.includes("connection test")) return out.end(chunk({ content: "Ready" }, true));
      if (messages.at(-1)?.role === "tool")
        return out.end(chunk({ content: "Waiting for the brief." }, true));
      if (users.at(-1)?.includes("wait for the brief")) {
        const call = {
          index: 0,
          id: "wait-for-brief",
          type: "function",
          function: {
            name: "tools__call",
            arguments: JSON.stringify({ name: "runs.wait", input: { minutes: 10, what: "Brief" } }),
          },
        };
        return out.end(chunk({ tool_calls: [call] }, true));
      }
      requests.push(users);
      if (requests.length > 1) return out.end(chunk({ content: name + " revised the outline." }, true));
      stream = out;
      out.write(chunk({ content: name + " started the outline. " }));
    },
    finish() {
      stream.end(chunk({ content: name + " finished the outline." }, true));
    },
  };
}

async function startTeam(app: Stage, page: Page, port: number, models: ReturnType<typeof provider>[]) {
  const ws = await app.workspace("Parallel team");
  const agents: (ReturnType<typeof provider> & { id: string; provider_id: string })[] = [];
  for (const model of models) {
    const { id: provider_id } = (await app.call(
      "providers.add",
      {
        name: model.name + " studio",
        manual_model: model.name,
        key: KEYS.good,
        base_url: `http://127.0.0.1:${port}/${model.name}`,
      },
      ws,
    )) as Provider;
    await app.call("providers.allow_work", { id: provider_id, allowed: true }, ws);
    const { id } = (await app.call(
      "agents.create",
      { name: model.name, provider_id, model: model.name },
      ws,
    )) as Agent;
    agents.push({ ...model, id, provider_id });
  }
  const { id } = (await app.call(
    "conversations.create",
    { title: "Parallel", agent_ids: agents.map((a) => a.id) },
    ws,
  )) as Conversation;
  // A resumed agent takes a slot too. This fixture explicitly permits both providers at once.
  const settings = (await app.call("conversations.channel", { id }, ws)) as ChannelSettings;
  await app.call("conversations.set_channel", { ...settings, active_limit: 2 }, ws);
  const input = { conversation_id: id };
  const chat = () => app.call("conversations.get", { id }, ws) as Promise<Conversation>;
  const history = () => app.call("messages.list", input, ws) as Promise<Message[]>;
  const runs = () => app.call("runs.list", input, ws) as Promise<Run[]>;
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: /Message Asha/ });
  // New group turns start in order. Resume the waiting one by id while
  // its teammate is already streaming, without changing any run in storage.
  await box.fill("@Asha wait for the brief");
  await box.press("Enter");
  await expect.poll(async () => (await chat()).active.map((r) => r.state)).toEqual(["waiting"]);
  const waiting = (await chat()).active[0]!;
  await box.fill("@Bina draft an outline");
  await box.press("Enter");
  await expect(page.getByText("Bina started the outline.")).toBeVisible();
  await app.call("runs.resume", { id: waiting.id, note: "Please draft an outline now" }, ws);
  await expect(page.getByText("Asha started the outline.")).toBeVisible();
  await expect
    .poll(async () => (await chat()).active)
    .toMatchObject([
      { id: waiting.id, agent_id: agents[0]!.id, state: "working", turn: waiting.turn + 1 },
      { agent_id: agents[1]!.id, state: "working", turn: 1 },
    ]);
  const active = (await chat()).active;
  const replies = active.map((run) => {
    const agent = agents.find((a) => a.id === run.agent_id)!;
    return { agent, run, article: page.getByRole("article", { name: agent.name + " said" }) };
  });
  for (const { agent, article } of replies) {
    await expect(article.last()).toContainText(agent.name + " started the outline.");
    expect(agent.requests).toHaveLength(1);
  }
  return { app, ws, input, box, chat, history, runs, first: replies[0]!, second: replies[1]! };
}

export const parallelTest = test.extend<{ team: Awaited<ReturnType<typeof startTeam>> }>({
  team: async ({ fresh, page }, give) => {
    const models = [provider("Asha"), provider("Bina")];
    const server = createServer(async (req, out) => {
      const model = models.find((m) => req.url === "/" + m.name + "/chat/completions");
      if (!model || req.method !== "POST") return out.writeHead(404).end();
      let body = "";
      for await (const part of req) body += part;
      model.respond(JSON.parse(body).messages, out);
    });
    const port = await listenLocal(server, 0);
    try {
      await give(await startTeam(fresh, page, port, models));
    } finally {
      server.close();
      server.closeAllConnections();
    }
  },
});

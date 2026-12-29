import { createServer } from "node:http";
import type { Agent, Conversation, Provider, Run } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

test("the chat still says who it is waiting for after a restart during an AI limit", async ({
  fresh: app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const model = "hall-desk-1";
  const booked = "The hall is booked for Friday.";
  const settled = "The evening is set for Friday.";
  let limited = true;
  const service = createServer(async (req, res) => {
    if (!req.url?.endsWith("/chat/completions")) return res.writeHead(404).end();
    let raw = "";
    for await (const bytes of req) raw += String(bytes);
    if (limited && raw.includes("Book the hall"))
      return res
        .writeHead(429, { "content-type": "application/json", "retry-after": "3600" })
        .end(JSON.stringify({ error: { code: "quota_exceeded", message: "Rate limit per day" } }));
    const reply = {
      model,
      choices: [{ index: 0, delta: { role: "assistant", content: booked }, finish_reason: "stop" }],
    };
    res
      .writeHead(200, { "content-type": "text/event-stream" })
      .end(`data: ${JSON.stringify(reply)}\n\ndata: [DONE]\n\n`);
  });
  const port = await listenLocal(service, 0);
  try {
    const ws = await app.workspace("Spring studio");
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const desk = (await app.call(
      "providers.add",
      { name: "Hall desk", base_url: `http://127.0.0.1:${port}/v1`, key: KEYS.good, manual_model: model },
      ws,
    )) as Provider;
    await app.call("providers.allow_work", { id: desk.id, allowed: true }, ws);
    await app.call("providers.set_default", { id: "openai", model: "small-test-1" }, ws);
    const nila = (await app.call(
      "agents.create",
      { name: "Nila", role: "Planner", provider_id: desk.id, model, wait_for_ai: true },
      ws,
    )) as Agent;
    app.ai.turns.push(
      {
        when: "Plan the spring evening",
        steps: [
          () => ({ tool: { name: "tasks.delegate", input: { agent: "Nila", title: "Book the hall" } } }),
          () => ({ text: "I asked Nila." }),
        ],
      },
      { when: booked, steps: [() => ({ text: settled })] },
    );
    const chat = (await app.call("conversations.create", { title: "Spring evening" }, ws)) as Conversation;
    await app.open(page, "/chat/" + chat.id, ws);
    await app.call("messages.send", { conversation_id: chat.id, text: "Plan the spring evening" }, ws);

    const runs = async () => (await app.call("runs.list", {}, ws)) as Run[];
    const run = async (id: string) => (await app.call("runs.get", { id }, ws)) as Run;
    await expect.poll(async () => (await runs()).some((r) => r.agent_id === nila.id)).toBe(true);
    const helper = (await runs()).find((r) => r.agent_id === nila.id)!;
    const lead = helper.parent_run_id!;
    await expect.poll(async () => (await run(helper.id)).waiting.map((w) => w.kind)).toEqual(["provider"]);
    await expect.poll(async () => (await run(lead)).state).toBe("waiting");
    const before = (await run(lead)).waiting;
    expect(before.map((w) => w.kind)).toEqual(["task"]);
    const line = page
      .getByRole("status")
      .filter({ has: page.getByRole("button", { name: "See progress and steps" }) });
    await expect(line).toContainText("Waiting for Nila (Book the hall)");

    await app.kill();
    await app.restart();
    await page.reload();
    await expect(line).toContainText("Waiting for Nila (Book the hall)");
    expect((await run(lead)).waiting).toEqual(before);
    expect((await run(helper.id)).state).toBe("waiting");
    await page.screenshot({ path: info.outputPath("waiting.png") });

    const speak = (language: "en" | "hi") =>
      page.evaluate((language) => {
        const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}") as object;
        localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language }));
      }, language);
    await speak("hi");
    await page.reload();
    await expect(page.getByText("Nila (Book the hall) का इंतज़ार है")).toBeVisible();
    await speak("en");
    await page.reload();

    limited = false;
    await app.call("runs.resume", { id: helper.id }, ws);
    await expect.poll(async () => (await run(lead)).state).toBe("done");
    await expect(
      page.getByRole("log", { name: "Conversation" }).getByText(settled, { exact: true }),
    ).toBeVisible();
    await expect(line).toHaveCount(0);
  } finally {
    service.close();
    service.closeAllConnections();
  }
});

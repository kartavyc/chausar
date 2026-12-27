import { randomUUID } from "node:crypto";
import { createServer } from "node:http";
import type {
  Agent,
  Conversation,
  Message,
  Provider,
  ReadOut,
  Run,
  RunCall,
  Task,
  TaskCreate,
} from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";
import { listenLocal } from "./loopback";

type ChatRequest = {
  model: string;
  messages: { role: string; content?: unknown }[];
  tools?: { function: { name: string } }[];
};

function callTool(request: ChatRequest, id: string, name: string, input: Record<string, unknown>) {
  const router = request.tools?.find((tool) => tool.function.name.endsWith("tools__call"));
  const direct = request.tools?.find((tool) => tool.function.name === name.replaceAll(".", "__"));
  const tool = router ?? direct;
  if (!tool) return { content: `Missing tool ${name}` };
  return {
    tool_calls: [
      {
        index: 0,
        id,
        type: "function",
        function: {
          name: tool.function.name,
          arguments: JSON.stringify(router ? { name, input } : input),
        },
      },
    ],
  };
}

test("a reviewed provider handoff after quota keeps the task result and excludes the old work chat", async ({
  fresh: app,
  page,
}) => {
  test.setTimeout(60_000);
  const primaryModel = "venue-desk-1";
  const nextModel = "invitation-desk-2";
  const prerequisite = "Record the booking confirmation";
  const taskTitle = "Write the final workshop invitation";
  const brief = "Draft the invitation for a 5 pm start with the confirmed venue.";
  const priorTime = "The booking was first entered for 5 pm.";
  const correction = "Correction: use 3 pm instead of 5 pm. The booking is already recorded.";
  const oldRule = "Use an abbreviation for the venue.";
  const newRule = "Use the full venue name in the invitation.";
  const venue = "Willow Hall " + randomUUID().slice(0, 8);
  const booking = "Confirmed venue: " + venue;
  const bookingPath = "booking.txt";
  const invitationPath = "invitation.txt";
  const privatePath = "internal-notes.txt";
  const privateNote = "private-contact-" + randomUUID();
  const privateReasoning = "provider-thought-" + randomUUID();
  const question = "What time was initially entered?";
  const result = `${venue}, 3 pm.`;
  const requests: ChatRequest[] = [];
  let limits = 0;
  const service = createServer(async (req, res) => {
    if (req.url?.endsWith("/models"))
      return res.writeHead(200, { "content-type": "application/json" }).end(
        JSON.stringify({
          data: [{ id: primaryModel }],
        }),
      );
    if (!req.url?.endsWith("/chat/completions")) return res.writeHead(404).end();
    let raw = "";
    for await (const chunk of req) raw += String(chunk);
    const body = JSON.parse(raw) as ChatRequest;
    requests.push(body);
    const newest = JSON.stringify(body.messages.findLast((message) => message.role === "user"));
    const outputs = body.messages.filter((message) => message.role === "tool");
    if (newest.includes(priorTime)) {
      limits++;
      return res
        .writeHead(429, { "content-type": "application/json", "retry-after": "3600" })
        .end(JSON.stringify({ error: { code: "quota_exceeded", message: "Rate limit per day" } }));
    }
    let delta: object = { content: "Ready." };
    if (newest.includes(prerequisite)) {
      delta = outputs.length
        ? { content: booking }
        : callTool(body, "record-booking", "files.write", { path: bookingPath, text: booking });
    }
    if (newest.includes(taskTitle)) {
      if (!outputs.length) delta = callTool(body, "read-notes", "files.read", { path: privatePath });
      else if (outputs.length === 1)
        delta = callTool(body, "ask-time", "messages.ask", { question, person_only: true });
      else delta = { reasoning_content: privateReasoning, content: "The confirmed venue is ready." };
    }
    const frame = {
      model: body.model,
      choices: [{ index: 0, delta, finish_reason: "tool_calls" in delta ? "tool_calls" : "stop" }],
    };
    res
      .writeHead(200, { "content-type": "text/event-stream" })
      .end(`data: ${JSON.stringify(frame)}\n\ndata: [DONE]\n\n`);
  });
  const port = await listenLocal(service, 0);
  try {
    const ws = await app.workspace("Workshop team");
    app.ai.models = [nextModel];
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const primary = (await app.call(
      "providers.add",
      {
        name: "Venue desk",
        base_url: `http://127.0.0.1:${port}/v1`,
        key: KEYS.good,
        manual_model: primaryModel,
      },
      ws,
    )) as Provider;
    await app.call("providers.allow_work", { id: primary.id, allowed: true }, ws);
    await app.call("providers.set_fallback", { providers: [{ id: "openai", model: nextModel }] }, ws);
    const first = (await app.call(
      "agents.create",
      {
        name: "Asha",
        provider_id: primary.id,
        model: primaryModel,
        wait_for_ai: true,
        autonomy: "prepare",
      },
      ws,
    )) as Agent;
    const next = (await app.call(
      "agents.create",
      {
        name: "Ravi",
        provider_id: "openai",
        model: nextModel,
        instructions: oldRule,
        autonomy: "prepare",
      },
      ws,
    )) as Agent;
    await app.call(
      "agents.update",
      { id: next.id, instructions: newRule, expected_instructions: oldRule },
      ws,
    );
    const group = (await app.call(
      "conversations.create",
      {
        title: "Workshop",
        kind: "group",
        agent_ids: [first.id, next.id],
      },
      ws,
    )) as Conversation;
    await app.call("files.write", { path: privatePath, text: privateNote }, ws);

    const create = (input: TaskCreate) =>
      app.call(
        "tasks.create",
        {
          agent_id: first.id,
          about: { type: "conversation", id: group.id },
          ...input,
        },
        ws,
      ) as Promise<Task>;
    const task = (id: string) => app.call("tasks.get", { id }, ws) as Promise<Task>;
    const run = (id: string) => app.call("runs.get", { id }, ws) as Promise<Run>;
    const calls = (id: string) => app.call("runs.calls", { id }, ws) as Promise<RunCall[]>;
    const messages = (id: string) =>
      app.call("messages.list", { conversation_id: id }, ws) as Promise<Message[]>;
    const read = (path: string) => app.call("files.read", { path }, ws) as Promise<ReadOut>;
    const known = await create({ title: prerequisite });
    await expect.poll(() => task(known.id)).toMatchObject({ state: "done", result: booking });
    const complete = await task(known.id);
    const beforeCalls = await calls(complete.run_id!);
    expect(beforeCalls).toMatchObject([{ name: "files.write", state: "done", input: { path: bookingPath } }]);
    const booked = await read(bookingPath);
    expect(booked).toMatchObject({ text: booking, file: { version: 1 } });
    app.ai.asked = [];
    app.ai.turns.push({
      when: correction,
      steps: [
        () => {
          const received = JSON.stringify(app.ai.asked!.at(-1)!.input);
          if (![booking, correction].every((word) => received.includes(word)))
            return { text: "The handoff omitted the correction or the booking." };
          return { tool: { name: "files.write", input: { path: invitationPath, text: result } } };
        },
        () => ({ text: result }),
      ],
    });
    const writing = await create({ title: taskTitle, brief, depends_on: [known.id] });
    const original = writing.run_id!;
    await expect.poll(() => run(original)).toMatchObject({ state: "waiting", waiting: [{ kind: "owner" }] });
    expect(JSON.stringify(requests)).toContain(privateNote);
    const oldChat = (await task(writing.id)).conversation_id!;
    const oldParts = (await messages(oldChat)).flatMap((message) => message.parts);
    expect(oldParts).toContainEqual({
      type: "thinking",
      text: privateReasoning,
    });
    const asked = oldParts.find((part) => part.type === "question" && part.text === question);
    if (asked?.type !== "question")
      throw new Error("The specialist did not ask the owner for the start time");
    expect((await run(original)).waiting[0]?.key).toBe(`question:${asked.id}`);
    await app.call("messages.answer", { id: asked.id, answer: priorTime }, ws);
    await expect
      .poll(() => run(original))
      .toMatchObject({
        state: "waiting",
        choice: { provider_id: primary.id },
        waiting: [{ kind: "provider", key: `provider:${primary.id}` }],
      });
    expect(limits).toBe(1);
    expect(JSON.stringify(requests.at(-1))).toContain(priorTime);
    expect(new Set(requests.map((request) => request.model))).toEqual(new Set([primaryModel]));
    const quota = await run(original);
    const originalCalls = await calls(original);
    expect(originalCalls).toMatchObject([
      { name: "files.read", state: "done", output: { text: privateNote } },
      { name: "messages.ask", state: "done" },
    ]);
    const beforeRestart = requests.length;
    expect(app.ai.asked).toHaveLength(0);

    await page.addInitScript(
      ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
      { url: app.url, token: app.token },
    );
    const route = `/chat/${group.id}`;
    await app.open(page, route, ws);
    const jobs = page.getByRole("region", { name: "Background tasks" });
    const job = jobs.getByRole("button", { name: /Write the final workshop invitation.*Waiting/ });
    await expect(job).toBeVisible();
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    await page.goto(app.url + route);
    await job.click();
    expect((await run(original)).waiting).toEqual(quota.waiting);
    expect(await task(known.id)).toEqual(complete);
    await jobs.getByRole("button", { name: "View task" }).click();
    await page.getByRole("combobox", { name: "Who", exact: true }).click();
    await page.getByRole("option", { name: next.name, exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Change who does this task" });
    await dialog.getByLabel("Directions for this attempt (optional)").fill(correction);
    await dialog.getByRole("button", { name: "Preview", exact: true }).click();
    await expect(dialog).toContainText(correction);
    await expect(dialog).toContainText(`Configured AI · OpenAI · ${nextModel}`);
    await expect(dialog).toContainText("Results from required tasks still go with the brief.");
    expect(requests).toHaveLength(beforeRestart);
    expect(app.ai.asked).toHaveLength(0);
    await dialog.getByRole("button", { name: "Stop and reassign", exact: true }).click();

    await expect
      .poll(() => task(writing.id))
      .toMatchObject({
        state: "done",
        agent_id: next.id,
        attempts: 2,
        result,
        brief,
        depends_on: [known.id],
      });
    const saved = await task(writing.id);
    expect(saved.run_id).not.toBe(original);
    expect(saved.conversation_id).not.toBe(oldChat);
    expect(await run(original)).toMatchObject({ state: "stopped" });
    expect(await calls(original)).toEqual(originalCalls);
    expect(await run(saved.run_id!)).toMatchObject({
      state: "done",
      choice: { provider_id: "openai", model: nextModel },
      result,
    });
    expect(app.ai.asked.map((body) => body.model)).toEqual([nextModel, nextModel]);
    const handoff = JSON.stringify(app.ai.asked[0]);
    for (const carried of [booking, correction, newRule]) expect(handoff).toContain(carried);
    const sentToNext = JSON.stringify(app.ai.asked);
    for (const excluded of [
      privateNote,
      privateReasoning,
      privatePath,
      oldRule,
      priorTime,
      oldChat,
      asked.id,
    ])
      expect(sentToNext).not.toContain(excluded);
    expect(requests).toHaveLength(beforeRestart);
    expect(await task(known.id)).toEqual(complete);
    expect(await calls(complete.run_id!)).toEqual(beforeCalls);
    expect(await read(bookingPath)).toEqual(booked);
    expect(await calls(saved.run_id!)).toMatchObject([
      { name: "files.write", state: "done", input: { path: invitationPath, text: result } },
    ]);
    expect(await read(invitationPath)).toMatchObject({ text: result, file: { version: 1 } });
    expect(await messages(saved.conversation_id!)).toContainEqual(
      expect.objectContaining({
        run_id: saved.run_id,
        provenance: { provider: "openai", model: nextModel },
        parts: expect.arrayContaining([{ type: "text", text: result }]),
      }),
    );
    await page.reload();
    await expect(
      jobs.getByRole("button", { name: /Write the final workshop invitation.*Done/ }),
    ).toBeVisible();
  } finally {
    service.close();
    service.closeAllConnections();
  }
});

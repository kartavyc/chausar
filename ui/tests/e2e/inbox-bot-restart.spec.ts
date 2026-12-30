import { createServer, type ServerResponse } from "node:http";
import type { Connection, ConnectStep, SendResult, ThreadRow, ThreadView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

function update(id: number, text: string, chat = 777) {
  return {
    update_id: id,
    message: {
      message_id: id * 10,
      date: Math.floor(Date.now() / 1000),
      chat: { id: chat, type: "private" },
      from: { id: chat, first_name: "Asha" },
      text,
    },
  };
}

function answer(response: ServerResponse, body: unknown, status = 200) {
  response.writeHead(status, { "content-type": "application/json" });
  response.end(JSON.stringify(body));
}

// Hold the actual direct requests until both connectors have reached the wire.
// There is no shared relay. Discord here uses its channel history endpoint.
async function bots(app: Stage) {
  const ws = await app.workspace("Print shop");
  const telegram: { offset: number; repaired: boolean; response: ServerResponse }[] = [];
  const discord: { after: string | null; repaired: boolean; response: ServerResponse }[] = [];
  const checks: ServerResponse[] = [];
  const sent: unknown[] = [];
  let holdNextCheck = false;
  const server = createServer(async (req, response) => {
    const url = new URL(req.url!, "http://127.0.0.1");
    let raw = "";
    for await (const chunk of req) raw += chunk;
    const body = raw ? JSON.parse(raw) : {};
    const path = url.pathname;
    if (holdNextCheck && (path === "/users/@me" || path.endsWith("/getMe"))) {
      holdNextCheck = false;
      checks.push(response);
      return;
    }
    if (path === "/users/@me") return answer(response, { id: "99", username: "Shop" });
    if (path === "/channels/7/messages" && req.method === "GET") {
      const after = url.searchParams.get("after");
      const repaired = req.headers.authorization === "Bot fixture-new";
      discord.push({ after, repaired, response });
      return;
    }
    const repaired = path.startsWith("/bot123:replacement/");
    if (path.endsWith("/getMe")) {
      return answer(response, { ok: true, result: { id: 42, first_name: "Desk", username: "desk_bot" } });
    }
    if (path.endsWith("/getUpdates")) {
      telegram.push({ offset: body.offset, repaired, response });
      return;
    }
    if (path.endsWith("/sendMessage")) {
      sent.push({ repaired, body });
      return answer(response, { ok: true, result: { message_id: 901, chat: { id: 777 } } });
    }
    answer(response, {}, 404);
  });
  const port = await listenLocal(server, 0);
  const config = { base_url: `http://127.0.0.1:${port}`, poll_seconds: 5, timeout_seconds: 30 };
  const call = (op: string, input: unknown) => app.call(op, input, ws);
  async function connect(connector: "telegram" | "discord") {
    const values =
      connector === "telegram" ? { token: "123:fictional" } : { token: "fixture", channels: "7" };
    const step = (await call("connections.start", { connector, config, values })) as ConnectStep;
    expect(step.step).toBe("done");
    return step.connection_id;
  }
  async function repair(id: string, token: string) {
    await call("connections.repair", { id });
    const done = await call("connections.finish", { connection_id: id, values: { token } });
    expect(done).toMatchObject({ connection: { id, state: "ready" } });
  }
  return {
    call,
    connect,
    repair,
    telegram,
    discord,
    checks,
    sent,
    holdCheck: () => {
      holdNextCheck = true;
    },
    connection: (id: string) => call("connections.get", { id }) as Promise<Connection>,
    threads: (channel: string) => call("inbox.threads", { channel }) as Promise<ThreadRow[]>,
    thread: (id: string) => call("inbox.thread", { id }) as Promise<ThreadView>,
    stop: () => closeLocal(server),
  };
}

test("Telegram receives after a reply while Discord resumes on the same restarted engine", async ({
  fresh,
}) => {
  test.setTimeout(75_000);
  const b = await bots(fresh);
  try {
    const tg = await b.connect("telegram");
    const dc = await b.connect("discord");
    await expect.poll(() => [b.telegram.length, b.discord.length]).toEqual([1, 1]);
    expect(b.telegram[0]!.offset).toBe(0);
    expect(b.discord[0]!.after).toBeNull();
    const first = update(10, "Before restart");
    answer(b.telegram[0]!.response, { ok: true, result: [first] });
    answer(b.discord[0]!.response, [
      { id: "50", channel_id: "7" },
      { id: "55", channel_id: "8" },
      { id: "56" },
    ]);
    await expect.poll(async () => (await b.connection(dc)).last_used_at).toBeTruthy();
    await expect.poll(() => b.threads("telegram")).toMatchObject([{ connection_id: tg }]);
    const thread = (await b.threads("telegram"))[0]!.id;
    await fresh.kill();
    await fresh.restart();

    await expect.poll(() => [b.telegram.length, b.discord.length], { timeout: 20_000 }).toEqual([2, 2]);
    expect(b.telegram[1]!.offset).toBe(11);
    expect(b.discord[1]!.after).toBe("50");
    await b.repair(tg, "123:replacement");
    answer(b.discord[1]!.response, [
      {
        id: "51",
        channel_id: "7",
        author: { id: "77", username: "Mira" },
        mentions: [{ id: "99" }],
        content: "Discord after restart",
        timestamp: new Date().toISOString(),
      },
    ]);
    answer(b.telegram[1]!.response, { ok: true, result: [update(900, "Late page", 888)] });
    await expect
      .poll(() => b.threads("discord"))
      .toMatchObject([{ connection_id: dc, preview: "Discord after restart" }]);
    await expect.poll(() => b.telegram.length, { timeout: 15_000 }).toBe(3);
    expect(b.telegram[2]).toMatchObject({ offset: 11, repaired: true });
    const resumed = update(11, "After restart");
    answer(b.telegram[2]!.response, { ok: true, result: [first, resumed, resumed] });
    await expect.poll(async () => (await b.thread(thread)).messages.length).toBe(2);

    const reply = { thread_id: thread, text: "Received", key: "print-reply" };
    const sent = (await b.call("inbox.send", reply)) as SendResult;
    expect(sent.state).toBe("sent");
    expect(await b.call("inbox.send", reply)).toMatchObject({ message: { id: sent.message.id } });
    await expect.poll(() => b.telegram.length, { timeout: 15_000 }).toBe(4);
    expect(b.telegram[3]).toMatchObject({ offset: 12, repaired: true });
    answer(b.telegram[3]!.response, { ok: true, result: [update(12, "After reply")] });
    await expect
      .poll(async () =>
        (await b.thread(thread)).messages.filter((m) => m.direction === "in").map((m) => m.text),
      )
      .toEqual(["Before restart", "After restart", "After reply"]);
    expect(await b.threads("telegram")).toMatchObject([{ id: thread, connection_id: tg }]);
    expect(b.sent).toEqual([{ repaired: true, body: { chat_id: "777", text: "Received" } }]);
    await expect.poll(() => b.discord[2]?.after).toBe("51");
  } finally {
    await b.stop();
  }
});

for (const connector of ["telegram", "discord"] as const) {
  test(`a late ${connector} health check cannot expire a repaired bot`, async ({ fresh }) => {
    const b = await bots(fresh);
    try {
      const id = await b.connect(connector);
      // The same refusal must still expire a current login.
      for (const repair of [true, false]) {
        b.holdCheck();
        const check = b.call("connections.test", { id });
        await expect.poll(() => b.checks.length).toBe(1);
        if (repair) await b.repair(id, connector === "telegram" ? "123:replacement" : "fixture-new");
        answer(b.checks.shift()!, { ok: false, error_code: 401 }, 401);
        const expected = repair ? { state: "ready", problem: null } : { state: "expired" };
        expect(await check).toMatchObject(expected);
        expect(await b.connection(id)).toMatchObject(expected);
      }
    } finally {
      await b.stop();
    }
  });
}

test("only a current Discord poll can expire the repaired channel connection", async ({ fresh }) => {
  const b = await bots(fresh);
  try {
    const id = await b.connect("discord");
    await expect.poll(() => b.discord.length).toBe(1);
    expect(b.discord[0]!.repaired).toBe(false);
    await b.repair(id, "fixture-new");
    answer(b.discord[0]!.response, {}, 401);
    await expect
      .poll(async () => (await b.connection(id)).state === "expired" || b.discord.length > 1, {
        timeout: 15_000,
      })
      .toBe(true);
    expect((await b.connection(id)).state).toBe("ready");
    expect(b.discord).toHaveLength(2);
    expect(b.discord[1]!.repaired).toBe(true);
    expect(await b.connection(id)).toMatchObject({ state: "ready", problem: null });
    answer(b.discord[1]!.response, {}, 401);
    await expect.poll(async () => (await b.connection(id)).state).toBe("expired");
  } finally {
    await b.stop();
  }
});

test("the first post in a previously empty Discord channel is filed and older pages cannot rewind it", async ({
  fresh,
}) => {
  test.setTimeout(45000);
  const b = await bots(fresh);
  try {
    await b.connect("discord");
    const next = async (index: number, after: string | null) => {
      await expect.poll(() => b.discord[index]?.after, { timeout: 15000 }).toBe(after);
      return b.discord[index]!.response;
    };
    answer(await next(0, null), []);
    const post = {
      id: "51",
      channel_id: "7",
      author: { id: "77", username: "Mira" },
      mentions: [{ id: "99" }],
      content: "First order",
      timestamp: new Date().toISOString(),
    };
    answer(await next(1, "0"), [post]);
    answer(await next(2, "51"), [{ ...post, id: "50", content: "Stale post" }]);
    await next(3, "51");
    const threads = await b.threads("discord");
    expect(threads).toMatchObject([{ preview: "First order" }]);
    expect((await b.thread(threads[0]!.id)).messages).toHaveLength(1);
  } finally {
    await b.stop();
  }
});

import { DatabaseSync } from "node:sqlite";
import type { Conversation, DigestSender, WorkflowRunView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";
import { KEYS } from "./ai";
import { caller } from "./seed";

type RoomMessage = { id: string; parts: { type: string; text?: string; count?: number }[] };
const tool = "messages.post_automated_update";

async function room(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Indigo workshop");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const chat = (await call("conversations.create", { title: "Stock room", kind: "group" })) as Conversation;
  await call("permissions.save", {
    policy: { title: "Post stock updates in the local fixture", rule: "allow", scope: { tools: [tool] } },
  });
  const makeSender = async (title: string) => {
    const { id } = (await call("workflows.save", {
      title,
      definition: {
        nodes: [
          { id: "start", kind: "trigger", config: { on: "manual" } },
          {
            id: "post",
            kind: "tool",
            config: {
              tool,
              input: {
                conversation_id: chat.id,
                text: "{{ trigger.text }}",
                request_id: "{{ trigger.key }}",
              },
            },
          },
        ],
        edges: [{ from: "start", to: "post" }],
      },
    })) as { id: string };
    return {
      id,
      async post(key: string, text: string, state = "done") {
        const run = (await call("workflows.run", { id, input: { text, key } })) as { id: string };
        await expect
          .poll(async () => ((await call("workflows.run_get", { id: run.id })) as WorkflowRunView).state)
          .toBe(state);
      },
    };
  };
  const senders = async () => (await call("conversations.digest_senders", { id: chat.id })) as DigestSender[];
  const messages = async (kind: string) =>
    ((await call("messages.list", { conversation_id: chat.id, limit: 100 })) as RoomMessage[]).filter(
      (message) => message.parts[0]?.type === kind,
    );
  const unread = async (read = call) =>
    ((await read("conversations.get", { id: chat.id })) as Conversation).unread;
  async function due(recover = false) {
    // Simulate the scheduled time passing while the engine is off. Restart, then let the durable
    // job decide what to do. No fixture creates a digest, a sender or a chat message in SQLite.
    await app.kill();
    const db = new DatabaseSync(`${app.home}/chausar.sqlite`);
    try {
      const at = Date.now() - 1000;
      db.exec("BEGIN");
      db.prepare("UPDATE room_digest_updates SET due_at=? WHERE workspace_id=? AND due_at IS NOT NULL").run(
        at,
        ws,
      );
      const queued = "WHERE workspace_id=? AND kind='agents.room_digest' AND state='queued'";
      if (recover) db.prepare(`DELETE FROM jobs ${queued}`).run(ws);
      else
        db.prepare(
          `UPDATE jobs SET run_at=?, payload=json_set(payload,'$.at',CAST(? AS INTEGER)) ${queued}`,
        ).run(at, at, ws);
      db.exec("COMMIT");
    } finally {
      db.close();
    }
    await app.restart();
  }
  return { ws, chat, call, senders, makeSender, messages, unread, due };
}

test("a member can open a bounded, deduplicated room digest after recovery", async ({
  fresh,
  page,
  browser,
}) => {
  test.setTimeout(75_000);
  const r = await room(fresh);
  const stock = await r.makeSender("Stock check");
  const shipping = await r.makeSender("Dispatch check");
  await expect(
    r.call(tool, { conversation_id: r.chat.id, text: "An owner cannot impersonate an automation" }),
  ).rejects.toThrow();
  await stock.post("opening", "Opening stock was counted.");
  expect(await r.messages("room_digest")).toHaveLength(0);
  expect(await r.unread()).toBe(1);
  await fresh.open(page, `/chat/${r.chat.id}`, r.ws);
  await page.getByRole("button", { name: "Automated senders" }).click();
  const settings = page.getByRole("dialog", { name: "Automated senders" });
  await expect(settings.getByText("Stock check")).toBeVisible();
  await settings.getByRole("checkbox", { name: "Group updates" }).check();
  await expect(settings.getByRole("spinbutton", { name: "Hours between digests" })).toHaveValue("6");
  await settings.getByRole("button", { name: "Save" }).click();
  await expect.poll(async () => (await r.senders())[0]?.hours).toBe(6);
  await page.close();

  const { code } = (await fresh.call(
    "devices.pair_start",
    {
      role: "member",
      name: "Mina",
      workspaces: [r.ws],
    },
    r.ws,
  )) as { code: string };
  const paired = await fetch(`${fresh.url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { token } = (await paired.json()).ok;
  const read = (op: string, input: object) => caller(fresh.url, token)(op, input, r.ws);
  await read("conversations.read", { id: r.chat.id });
  await expect(
    read("conversations.set_digest", {
      conversation_id: r.chat.id,
      sender_id: stock.id,
      revision: (await r.senders())[0]!.revision,
      hours: null,
      count_unread: false,
    }),
  ).rejects.toThrow();
  expect(await r.unread(read)).toBe(0);

  await stock.post("first", "Indigo labels counted.");
  await stock.post("first", "Indigo labels counted.");
  await stock.post("first", "Different text must conflict.", "failed");
  await stock.post("second", "Indigo labels counted.");
  for (let i = 0; i < 19; i++) await stock.post(`item-${i}`, `Box ${i} was counted.`);
  await shipping.post("first", "Dispatch remains an ordinary update.");
  const originalIds = (await r.messages("automated_update")).map((m) => m.id);
  expect(originalIds).toHaveLength(23);
  expect(await r.messages("room_digest")).toHaveLength(0);
  expect(await r.unread(read)).toBe(1);
  await r.due(true);
  await expect.poll(async () => (await r.messages("room_digest")).length).toBe(2);
  expect(await r.unread(read)).toBe(3);
  const catchUp = (await read("conversations.catch_up", { id: r.chat.id })) as {
    total: number;
    points: object[];
  };
  expect(catchUp).toMatchObject({ total: 3 });
  expect(catchUp.points).toHaveLength(3);
  const digests = await r.messages("room_digest");
  expect(digests.map((m) => m.parts[0]!.count).sort((a, b) => Number(a) - Number(b))).toEqual([1, 20]);
  const entries = (await Promise.all(digests.map((m) => read("messages.digest_entries", { id: m.id })))) as {
    message_id: string;
  }[][];
  const grouped = entries.flat().map((entry) => entry.message_id);
  expect(grouped).toHaveLength(21);
  expect(new Set(grouped).size).toBe(21);
  expect(originalIds).toEqual((await r.messages("automated_update")).map((m) => m.id));
  await stock.post("first", "Indigo labels counted.");
  expect(await r.messages("automated_update")).toHaveLength(23);
  await read("conversations.read", { id: r.chat.id });
  expect(await r.unread(read)).toBe(0);

  const other = await fresh.workspace("Private catalogue");
  await expect(
    caller(fresh.url, token)("messages.digest_entries", { id: digests[0]!.id }, other),
  ).rejects.toThrow();
  const member = await browser.newContext();
  try {
    const tab = await member.newPage();
    await tab.goto(`${fresh.url}/#token=${token}`);
    await expect(tab.locator("main").first()).toBeVisible();
    await tab.goto(`${fresh.url}/chat/${r.chat.id}`);
    const card = tab.getByRole("region", { name: "Room digest" }).last();
    await card.getByRole("button", { name: "View updates" }).click();
    await expect(card.getByRole("link", { name: "Open original update" }).first()).toBeVisible();
  } finally {
    await member.close();
  }
});

test("stopping a digest releases pending originals, and Hindi controls resume with new updates", async ({
  fresh,
  page,
}) => {
  test.setTimeout(45_000);
  const r = await room(fresh);
  const sender = await r.makeSender("Paper stock");
  await sender.post("initial", "The trial started.");
  const save = async (hours: number | null, count_unread: boolean) => {
    const [s] = await r.senders();
    await r.call("conversations.set_digest", {
      conversation_id: r.chat.id,
      sender_id: sender.id,
      revision: s!.revision,
      hours,
      count_unread,
    });
  };
  await save(1, true);
  await sender.post("pending", "The pending original stays in the room.");
  expect(await r.unread()).toBe(1);
  await save(null, true);
  expect(await r.unread()).toBe(2);
  expect(await r.call("jobs.list", {})).toContainEqual(
    expect.objectContaining({ kind: "agents.room_digest", state: "cancelled" }),
  );
  await r.due();
  expect(await r.messages("room_digest")).toHaveLength(0);

  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await fresh.open(page, `/chat/${r.chat.id}`, r.ws);
  await page.getByRole("button", { name: "अपने आप अपडेट भेजने वाले" }).click();
  const dialog = page.getByRole("dialog", { name: "अपने आप अपडेट भेजने वाले" });
  await dialog.getByRole("checkbox", { name: "अपडेट एक साथ दिखाएँ" }).check();
  await dialog.getByRole("checkbox", { name: "अपडेट के सार को अपठित गिनें" }).uncheck();
  await dialog.getByRole("button", { name: "सहेजें", exact: true }).click();
  await expect.poll(async () => (await r.senders())[0]?.count_unread).toBe(false);
  await dialog.getByRole("button", { name: "बंद करें", exact: true }).filter({ hasText: "बंद करें" }).click();
  await expect(dialog).toBeHidden();
  await sender.post("future", "A new batch begins here.");
  await r.call("conversations.read", { id: r.chat.id });
  await r.due();
  await expect.poll(async () => (await r.messages("room_digest")).length).toBe(1);
  const [digest] = await r.messages("room_digest");
  expect(await r.unread()).toBe(0);
  expect(await r.call("messages.digest_entries", { id: digest!.id })).toMatchObject([
    { excerpt: "A new batch begins here." },
  ]);
  await page.reload();
  const card = page.getByRole("region", { name: "चैट के अपडेट का सार" });
  await card.getByRole("button", { name: "अपडेट देखें" }).click();
  await expect(card.getByText("A new batch begins here.")).toBeVisible();
  await card.getByRole("link", { name: "मूल अपडेट खोलें" }).click();
  await expect(page).toHaveURL(/\?message=msg_/);
  await expect(page.getByText("The pending original stays in the room.", { exact: true })).toBeVisible();
});

import { DatabaseSync } from "node:sqlite";
import type { Conversation, DigestEntry, DigestSender, WorkflowRunView } from "../../src/contracts";
import { expect, type Stage, test } from "./fixtures";
import { KEYS } from "./ai";
import { caller } from "./seed";

type RoomMessage = {
  id: string;
  run_id?: string | null;
  parts: { type: string; attention?: string; text?: string; count?: number }[];
};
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
  await settings.getByRole("radio", { name: "Group updates" }).check();
  await expect(settings.getByRole("spinbutton", { name: "Hours between digests" })).toHaveValue("6");
  await settings.getByRole("button", { name: "Save" }).click();
  await expect.poll(async () => (await r.senders())[0]?.hours).toBe(6);
  await expect.poll(() => r.unread()).toBe(0);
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
  const { token, device_id } = (await paired.json()).ok;
  const read = (op: string, input: object) => caller(fresh.url, token)(op, input, r.ws);
  await read("conversations.read", { id: r.chat.id });
  await expect(read("conversations.digest_senders", { id: r.chat.id })).rejects.toThrow();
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
  const originals = await r.messages("automated_update");
  const dispatch = originals.find((m) => m.parts[0]?.text === "Dispatch remains an ordinary update.")!;
  const originalIds = originals.map((m) => m.id);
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
  const entries = (await Promise.all(
    digests.map((m) => read("messages.digest_entries", { id: m.id })),
  )) as DigestEntry[][];
  const grouped = entries.flat().map((entry) => entry.message_id);
  expect(grouped).toHaveLength(21);
  const batched = originals.filter(
    (m) => m.id !== dispatch.id && m.parts[0]?.text !== "Opening stock was counted.",
  );
  expect(new Set(grouped)).toEqual(new Set(batched.map((m) => m.id)));
  expect(originalIds).toEqual((await r.messages("automated_update")).map((m) => m.id));
  await stock.post("first", "Indigo labels counted.");
  expect(await r.messages("automated_update")).toHaveLength(23);
  // Inspecting excerpts is not a visit to the end of the transcript.
  expect(await r.unread(read)).toBe(3);

  const other = await fresh.workspace("Private catalogue");
  await expect(
    caller(fresh.url, token)("messages.digest_entries", { id: digests[0]!.id }, other),
  ).rejects.toThrow();
  await expect(caller(fresh.url, token)("messages.get", { id: grouped[0] }, other)).rejects.toThrow();
  await expect(r.call("messages.digest_entries", { id: grouped[0] })).rejects.toThrow();
  const member = await browser.newContext();
  try {
    const tab = await member.newPage();
    await tab.goto(`${fresh.url}/#token=${token}`);
    await expect(tab.locator("main").first()).toBeVisible();
    await tab.goto(`${fresh.url}/chat/${r.chat.id}`);
    await expect(tab.getByRole("button", { name: "Automated senders" })).toHaveCount(0);
    const card = tab.getByRole("region", { name: "Room digest" }).last();
    await expect.poll(() => r.unread(read)).toBe(0);
    await card.getByRole("button", { name: "View updates" }).click();
    const original = card.getByRole("link", { name: "Open original update" }).first();
    const target = new URL((await original.getAttribute("href"))!, fresh.url).searchParams.get("message");
    expect(grouped).toContain(target);
    await original.click();
    await expect(tab.locator(`article#${target}`)).toBeInViewport();
  } finally {
    await member.close();
  }

  // Removing an unread digest must not turn its originals into new unread messages.
  expect(await r.unread()).toBe(3);
  const full = digests.find((m) => m.parts[0]?.count === 20)!;
  await r.call("messages.remove", { id: full.id });
  await expect(read("messages.digest_entries", { id: full.id })).rejects.toThrow();
  expect(await r.unread()).toBe(2);
  expect(await r.unread(read)).toBe(0);
  expect(await r.messages("automated_update")).toHaveLength(23);
  await r.due();
  await stock.post("first", "Indigo labels counted.");
  const [remaining] = await r.messages("room_digest");
  expect(await r.unread()).toBe(2);
  expect(await r.unread(read)).toBe(0);
  expect(await r.call("conversations.catch_up", { id: r.chat.id })).toMatchObject({
    total: 2,
    points: [{ id: dispatch.id }, { id: remaining!.id }],
  });
  await expect(read("messages.digest_entries", { id: remaining!.id })).resolves.toHaveLength(1);
  await fresh.call("devices.revoke", { id: device_id });
  await expect(read("messages.digest_entries", { id: remaining!.id })).rejects.toThrow();
  await expect(read("messages.get", { id: grouped[0] })).rejects.toThrow();
});

test("stopping a digest releases pending originals, and Hindi controls resume with new updates", async ({
  fresh,
  page,
}) => {
  test.setTimeout(45_000);
  const r = await room(fresh);
  await page.setViewportSize({ width: 360, height: 720 });
  const sender = await r.makeSender("PaperStock".repeat(7));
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
  await expect.poll(() => r.unread()).toBe(0);
  await dialog.getByRole("radio", { name: "अपडेट एक साथ दिखाएँ" }).press("Space");
  const interval = dialog.getByRole("spinbutton");
  await interval.fill("721");
  await expect(dialog.getByRole("button", { name: "सहेजें", exact: true })).toBeDisabled();
  await interval.fill("1");
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await dialog.getByRole("checkbox", { name: "अपडेट के सार को अपठित गिनें" }).uncheck();
  await dialog.getByRole("button", { name: "सहेजें", exact: true }).click();
  await expect.poll(async () => (await r.senders())[0]?.count_unread).toBe(false);
  await dialog.getByRole("button", { name: "बंद करें", exact: true }).filter({ hasText: "बंद करें" }).click();
  await expect(dialog).toBeHidden();
  await page.goto("about:blank");
  const fullText = "काग़ज़ की गिनती ".repeat(21) + "अंतिम गिनती 54";
  await sender.post("future", fullText);
  await sender.post("other", "Another count.");
  await r.due();
  await expect.poll(async () => (await r.messages("room_digest")).length).toBe(1);
  const [digest] = await r.messages("room_digest");
  expect(await r.unread()).toBe(0);
  const entries = (await r.call("messages.digest_entries", { id: digest!.id })) as DigestEntry[];
  expect(entries.map((entry) => entry.excerpt)).toEqual([fullText.slice(0, 240) + "…", "Another count."]);
  await fresh.open(page, `/chat/${r.chat.id}`, r.ws);
  const card = page.getByRole("region", { name: "चैट के अपडेट का सार" });
  const expand = card.getByRole("button", { name: "अपडेट देखें" });
  await expand.click();
  await expect(card.getByText("Another count.")).toBeVisible();
  expect(await card.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await card.getByRole("button", { name: "अपडेट छिपाएँ" }).click();
  await r.call("messages.remove", { id: entries[1]!.message_id });
  await sender.post("other", "Another count.", "failed");
  await expand.click();
  await expect(card.getByText("कुछ मूल अपडेट उपलब्ध नहीं हैं।")).toBeVisible();
  await expect(card.getByText("Another count.")).toHaveCount(0);
  const target = entries[0]!.message_id;
  await card.getByRole("link", { name: "मूल अपडेट खोलें" }).click();
  await expect(page).toHaveURL(new RegExp(`[?]message=${target}$`));
  const article = page.locator(`article#${target}`);
  await expect(article).toBeInViewport();
  await expect(article).toContainText(fullText);
  expect(await article.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await r.call("messages.remove", { id: target });
  await page.goto(fresh.url + "/chat/" + r.chat.id);
  await expand.click();
  await expect(card.getByText("मूल अपडेट उपलब्ध नहीं हैं।")).toBeVisible();
  await expect(card.getByRole("link")).toHaveCount(0);
});

test("one sender changes delivery during incoming updates, with no replay or agent work", async ({
  fresh,
  page,
}) => {
  test.setTimeout(60_000);
  const r = await room(fresh);
  fresh.ai.asked = [];
  const paper = await r.makeSender("Paper");
  const ink = await r.makeSender("Ink");
  await paper.post("first", "First paper count");
  await ink.post("first", "First ink count");
  const open = () => fresh.open(page, `/chat/${r.chat.id}`, r.ws);
  const leave = () => page.goto("about:blank");
  await open();
  await expect.poll(() => r.unread()).toBe(0);
  await page.getByRole("button", { name: "Automated senders" }).click();
  const dialog = page.getByRole("dialog");
  const row = (name: string) =>
    dialog.getByRole("listitem").filter({ has: page.getByRole("group", { name, exact: true }) });
  async function save(name: string, mode: DigestSender["mode"], label = "Save") {
    const button = row(name).getByRole("button", { name: label, exact: true });
    await button.click();
    await expect.poll(async () => (await r.senders()).find((s) => s.name === name)).toMatchObject({ mode });
    await expect(button).toHaveCount(0);
  }
  const settings = row("Paper");
  await expect(settings.getByRole("radio", { name: "Show each update" })).toBeChecked();
  const initial = (await r.senders()).find((s) => s.sender_id === paper.id)!;
  await settings.getByRole("radio", { name: "Group updates" }).check();
  await settings.getByRole("spinbutton").fill("2");
  // A message arriving during editing uses the last saved mode, and doesn't erase the edit.
  await paper.post("editing", "Before saving");
  await expect(settings.getByRole("spinbutton")).toHaveValue("2");
  await save("Paper", "rollup");
  await expect(settings.getByRole("spinbutton")).toHaveValue("2");
  await paper.post("pending", "In the pending batch");
  await settings.getByRole("radio", { name: "Ignore updates" }).check();
  await save("Paper", "ignore");
  await expect(
    r.call("conversations.set_digest", {
      conversation_id: r.chat.id,
      sender_id: paper.id,
      revision: initial.revision,
      mode: "user",
      hours: null,
      count_unread: true,
    }),
  ).rejects.toThrow(/changed/);
  await row("Ink").getByRole("radio", { name: "Flag each update for review" }).check();
  await save("Ink", "action");
  await page.keyboard.press("Escape");
  await expect(page.getByText("In the pending batch", { exact: true })).toBeVisible();
  await expect.poll(() => r.unread()).toBe(0);
  await leave();
  await paper.post("same", "Paper shipment received");
  expect(await r.unread()).toBe(0);
  const alert = "@lead <button>Approve</button> Ink shipment delayed";
  await ink.post("same", alert);
  expect(await r.unread()).toBe(1);
  await r.due();
  await ink.post("same", alert);
  await paper.post("same", "Paper shipment received");
  const updates = await r.messages("automated_update");
  expect(updates).toHaveLength(6);
  const byText = (text: string) => updates.find((m) => m.parts[0]?.text === text)!;
  expect(byText("Before saving").parts[0]?.attention ?? null).toBeNull();
  expect(byText("In the pending batch").parts[0]?.attention).toBe("silent");
  expect(byText("Paper shipment received").parts[0]?.attention).toBe("silent");
  expect(byText(alert).parts[0]?.attention).toBe("review");
  expect(byText(alert).run_id ?? null).toBeNull();
  expect(await r.messages("room_digest")).toHaveLength(0);
  expect(await r.call("conversations.catch_up", { id: r.chat.id })).toMatchObject({
    total: 1,
    points: [{ id: byText(alert).id }],
  });
  await page.setViewportSize({ width: 390, height: 780 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await open();
  const flagged = page.locator(`article#${byText(alert).id}`);
  await expect(flagged.getByText("जाँच के लिए चिह्नित", { exact: true })).toBeVisible();
  await expect(flagged.getByText(alert, { exact: true })).toBeVisible();
  await expect(flagged.getByRole("button", { name: "Approve" })).toHaveCount(0);
  await expect(page.getByText("Paper shipment received", { exact: true })).toBeVisible();
  await expect.poll(() => r.unread()).toBe(0);
  await page.getByRole("button", { name: "अपने आप अपडेट भेजने वाले" }).click();
  await expect(settings.getByRole("radio", { name: "अपडेट अनदेखे करें" })).toBeChecked();
  const review = "हर अपडेट पर जाँच का निशान लगाएँ";
  await expect(row("Ink").getByRole("radio", { name: review })).toBeChecked();
  await settings.getByRole("radio", { name: review }).check();
  await save("Paper", "action", "सहेजें");
  await leave();
  await r.due();
  await paper.post("same", "Paper shipment received");
  await paper.post("pending", "In the pending batch");
  expect(await r.unread()).toBe(0);
  await paper.post("later", "Check the second shipment");
  expect(await r.unread()).toBe(1);
  await open();
  await expect(page.getByText("जाँच के लिए चिह्नित", { exact: true })).toHaveCount(2);
  await expect.poll(() => r.unread()).toBe(0);
  await page.getByRole("button", { name: "अपने आप अपडेट भेजने वाले" }).click();
  await settings.getByRole("radio", { name: "हर अपडेट अलग दिखाएँ" }).check();
  await save("Paper", "user", "सहेजें");
  await leave();
  await paper.post("later", "Check the second shipment");
  expect(await r.unread()).toBe(0);
  await paper.post("last", "Third shipment received");
  await r.due();
  expect(await r.unread()).toBe(1);
  const last = await r.messages("automated_update");
  expect(last).toHaveLength(8);
  expect(last.filter((m) => m.parts[0]?.attention === "review")).toHaveLength(2);
  expect(
    last.find((m) => m.parts[0]?.text === "Third shipment received")!.parts[0]?.attention ?? null,
  ).toBeNull();
  expect(await r.call("runs.list", {})).toEqual([]);
  expect(fresh.ai.asked).toEqual([]);
});

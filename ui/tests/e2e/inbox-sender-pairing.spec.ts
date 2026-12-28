import { createHmac } from "node:crypto";
import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Locator, Page } from "@playwright/test";
import { standIn } from "../look/connect-seed";
import { expect, test, type Stage } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";
import { mailbox } from "./mock-gmail";
import { pairMember } from "./pair-member";
import { standInPhone } from "./phone-stand-in";
import { caller } from "./seed";
import { lostEmail } from "./uncertain-email";

type AgentRow = { id: string; name: string };
type ThreadRow = {
  id: string;
  channel: string;
  group_chat: boolean;
  external_thread: string;
  person_name?: string | null;
  assigned_agent?: string | null;
};
type ThreadView = {
  thread: ThreadRow;
  reply_revision: string;
  messages: { id: string; text: string; direction: string }[];
  follow_ups: { id: string; state: string }[];
};
type PairingStatus = {
  available: boolean;
  agent_id: string | null;
  expires_at: number | null;
};

const CODE_RE = /CHAUSAR-[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}/;
const ASHA = "+91 98111 00000";
const ROHAN = "+91 98111 00001";

function blockExternal(page: Page) {
  return page.route(/^https?:\/\/(?!127\.0\.0\.1(?::\d+)?\/)/, (route) => route.abort());
}

async function setLanguage(page: Page, language: "en" | "hi") {
  await page.evaluate((lang) => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: lang }));
  }, language);
  await page.reload();
}

async function selectAgent(dialog: Locator, name: string) {
  await dialog.getByRole("combobox", { name: "Agent for this chat" }).click();
  await dialog.page().getByRole("option", { name, exact: true }).click();
}

async function extractCode(dialog: Locator): Promise<string> {
  const line = dialog.getByText(CODE_RE);
  await expect(line).toBeVisible();
  const match = CODE_RE.exec((await line.textContent()) ?? "")?.[0];
  expect(match).toBeTruthy();
  return match!;
}

/** Check every column of every user table so no raw pairing secret ever lands in SQLite. */
function inDb(home: string, needle: string): boolean {
  const db = new DatabaseSync(join(home, "chausar.sqlite"), { readOnly: true });
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const tables = db
      .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
      .all() as { name: string }[];
    for (const { name } of tables) {
      const safeTable = name.replaceAll('"', '""');
      let cols: { name: string }[];
      try {
        cols = db.prepare(`PRAGMA table_info("${safeTable}")`).all() as { name: string }[];
      } catch {
        continue;
      }
      for (const { name: col } of cols) {
        const safeCol = col.replaceAll('"', '""');
        try {
          const hit = db
            .prepare(
              `SELECT 1 AS found FROM "${safeTable}" WHERE instr(CAST("${safeCol}" AS TEXT), ?) > 0 LIMIT 1`,
            )
            .get(needle) as { found?: number } | undefined;
          if (hit?.found === 1) return true;
        } catch {
          // Virtual or shadow tables that cannot be scanned as text are skipped.
        }
      }
    }
    return false;
  } finally {
    db.close();
  }
}

function assertNotInDb(home: string, codes: string[]) {
  for (const code of codes) {
    const secret = code.replace(/^CHAUSAR-/, "");
    expect(inDb(home, secret), `uppercase secret from ${code} was stored in SQLite`).toBe(false);
    expect(inDb(home, secret.toLowerCase()), `lowercase secret from ${code} was stored in SQLite`).toBe(
      false,
    );
  }
}

async function postForgedWhatsApp(engineUrl: string, connectionId: string, from: string, text: string) {
  const wa = from.replace(/\D/g, "");
  const body = JSON.stringify({
    object: "whatsapp_business_account",
    entry: [
      {
        id: "9001",
        changes: [
          {
            field: "messages",
            value: {
              messaging_product: "whatsapp",
              metadata: { display_phone_number: "442079460000", phone_number_id: "1550" },
              contacts: [{ profile: { name: "Asha Verma" }, wa_id: wa }],
              messages: [
                {
                  from: wa,
                  id: "wamid.forged",
                  timestamp: String(Math.floor(Date.now() / 1000)),
                  type: "text",
                  text: { body: text },
                },
              ],
            },
          },
        ],
      },
    ],
  });
  const sig = `sha256=${createHmac("sha256", "wrong-secret").update(body).digest("hex")}`;
  const res = await fetch(`${engineUrl}/hooks/connect/whatsapp/${connectionId}`, {
    method: "POST",
    headers: { "content-type": "application/json", "x-hub-signature-256": sig },
    body,
  });
  return res.status;
}

async function pairViewer(app: Stage, workspace: string) {
  const { code } = (await app.call("devices.pair_start", {
    role: "viewer",
    workspaces: [workspace],
    name: "Fictional viewer",
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Fictional viewer" }),
  });
  const result = (await response.json()) as { ok?: { token: string } };
  if (!result.ok) throw new Error("Could not pair the fictional viewer");
  return { token: result.ok.token, call: caller(app.url, result.ok.token) };
}

/** Local loopback Telegram Bot API stand-in supporting both direct and group chats dynamically. */
async function telegramStandIn() {
  const updates: { update_id: number; message: Record<string, unknown> }[] = [];
  const sent: unknown[] = [];
  let nextId = 0;
  const server = createServer((req, res) => {
    let body = "";
    req.on("data", (chunk: Buffer) => (body += chunk.toString("utf8")));
    req.on("end", () => {
      const method = (req.url ?? "").split("/").pop() ?? "";
      const ok = (result: unknown) => {
        res.setHeader("content-type", "application/json");
        res.end(JSON.stringify({ ok: true, result }));
      };
      const input = body ? (JSON.parse(body) as { offset?: number }) : {};
      if (method === "getMe")
        return ok({ id: 42, is_bot: true, first_name: "Studio bot", username: "studio_bot" });
      if (method === "getUpdates") return ok(updates.filter((u) => u.update_id >= (input.offset ?? 0)));
      if (method === "sendMessage") {
        sent.push(input);
        return ok({ message_id: 9000 + sent.length, chat: { id: 1 }, date: Math.floor(Date.now() / 1000) });
      }
      ok(true);
    });
  });
  const port = await listenLocal(server, 0);
  return {
    url: `http://127.0.0.1:${port}`,
    sent,
    push(entry: { chat: number; from: number; name: string; text: string; group?: boolean; title?: string }) {
      const id = ++nextId;
      updates.push({
        update_id: id,
        message: {
          message_id: id,
          date: Math.floor(Date.now() / 1000),
          text: entry.text,
          chat: entry.group
            ? { id: entry.chat, type: "group", title: entry.title ?? "Neighbours" }
            : { id: entry.chat, type: "private" },
          from: { id: entry.from, first_name: entry.name },
        },
      });
    },
    stop: () => closeLocal(server),
  };
}

test("owner pairs a direct WhatsApp sender once, cancels pending codes, and keeps codes private in English and Hindi", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  await blockExternal(page);
  const ws = await app.workspace("Sender pairing shop");
  const firstDesk = (await app.call("agents.create", { name: "First desk" }, ws)) as AgentRow;
  const secondDesk = (await app.call("agents.create", { name: "Second desk" }, ws)) as AgentRow;
  const archivedDesk = (await app.call("agents.create", { name: "Archived desk" }, ws)) as AgentRow;
  await app.call("agents.archive", { id: archivedDesk.id }, ws);

  const phone = await standInPhone();
  const createdCodes: string[] = [];
  try {
    const waId = await phone.connect((op, input) => app.call(op, input, ws), app.url);
    await phone.writes(ASHA, "Asha Verma", "Table for two at 7 pm?");
    const threads = (await app.call("inbox.threads", { channel: "whatsapp" }, ws)) as ThreadRow[];
    const asha = threads.find((row) => row.person_name === "Asha Verma");
    expect(asha).toBeTruthy();
    await app.call("inbox.assign", { thread_id: asha!.id, agent_id: firstDesk.id }, ws);
    await app.call(
      "inbox.follow_up",
      { thread_id: asha!.id, text: "Still coming at 7 pm?", after_hours: 48 },
      ws,
    );

    const threadView = () => app.call("inbox.thread", { id: asha!.id }, ws) as Promise<ThreadView>;
    const pairingStatus = () =>
      app.call("inbox.pairing", { thread_id: asha!.id }, ws) as Promise<PairingStatus>;

    await app.open(page, `/inbox?t=${asha!.id}`, ws);
    await expect(page.getByRole("combobox", { name: "Handled by" })).toContainText("First desk");

    const pairBtn = page.getByRole("button", { name: "Pair with an agent", exact: true });
    await expect(pairBtn).toBeVisible();
    await pairBtn.focus();
    await page.keyboard.press("Enter");

    const dialog = page.getByRole("dialog", { name: "Pair Asha Verma with an agent" });
    await expect(dialog).toBeVisible();
    await expect(
      dialog.getByText("Only this direct chat moves. Group chats keep the agent they have.", { exact: true }),
    ).toBeVisible();
    const makeBtn = dialog.getByRole("button", { name: "Make a pairing code", exact: true });
    await expect(makeBtn).toHaveAttribute("aria-disabled", "true");

    // Current and archived agents are excluded from the pairing choices.
    await dialog.getByRole("combobox", { name: "Agent for this chat" }).click();
    await expect(page.getByRole("option", { name: "First desk", exact: true })).toHaveCount(0);
    await expect(page.getByRole("option", { name: "Archived desk", exact: true })).toHaveCount(0);
    await page.getByRole("option", { name: "Second desk", exact: true }).click();
    await expect(makeBtn).not.toHaveAttribute("aria-disabled", "true");
    await makeBtn.click();

    await expect(
      dialog.getByText("Ask Asha Verma to send exactly this in the same chat. It is shown only now.", {
        exact: true,
      }),
    ).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Copy the pairing code", exact: true })).toBeVisible();
    await expect(dialog.getByRole("status")).toContainText(
      /Waiting for Asha Verma\. The code works for \d+ more minutes\./,
    );
    const code1 = await extractCode(dialog);
    createdCodes.push(code1);

    // The status API confirms a waiting code without ever returning the secret.
    const pendingStatus = await pairingStatus();
    expect(pendingStatus).toMatchObject({
      available: true,
      agent_id: secondDesk.id,
      expires_at: expect.any(Number),
    });
    expect(JSON.stringify(pendingStatus)).not.toContain(code1.replace(/^CHAUSAR-/, ""));
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);

    // Closing the dialog or reloading discards the code from the UI.
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(pairBtn).toBeFocused();
    await expect(page.getByText(code1)).toHaveCount(0);
    await expect(
      page.getByText("A pairing code for Second desk is waiting to be used.", { exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("button", { name: "Cancel this code", exact: true })).toBeVisible();

    await page.reload();
    await expect(
      page.getByText("A pairing code for Second desk is waiting to be used.", { exact: true }),
    ).toBeVisible();
    await expect(page.getByText(code1)).toHaveCount(0);

    // Hindi UI and narrow viewport render without overflow, and cancellation works outside the dialog.
    await page.setViewportSize({ width: 390, height: 844 });
    await setLanguage(page, "hi");
    await expect(
      page.getByText("Second desk के लिए बनाया गया कोड इस्तेमाल होने के इंतज़ार में है।", { exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("button", { name: "एजेंट से जोड़ें", exact: true })).toBeVisible();
    const cancelHi = page.getByRole("button", { name: "यह कोड रद्द करें", exact: true });
    await expect(cancelHi).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await cancelHi.click();
    await expect(cancelHi).toHaveCount(0);
    await expect(
      page.getByText("Second desk के लिए बनाया गया कोड इस्तेमाल होने के इंतज़ार में है।", { exact: true }),
    ).toHaveCount(0);

    // Sending the cancelled code does not move the conversation or file a message.
    await phone.writes(ASHA, "Asha Verma", code1);
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);
    expect((await threadView()).messages).toHaveLength(1);

    await page.setViewportSize({ width: 1280, height: 720 });
    await setLanguage(page, "en");

    // Cancel inside the open dialog transitions immediately to the ended state.
    await pairBtn.click();
    await selectAgent(dialog, "Second desk");
    await makeBtn.click();
    const code2 = await extractCode(dialog);
    createdCodes.push(code2);
    await dialog.getByRole("button", { name: "Cancel this code", exact: true }).click();
    await expect(dialog.getByRole("status")).toHaveText("This code is no longer active.");
    await expect(dialog.getByText(code2)).toHaveCount(0);
    await phone.writes(ASHA, "Asha Verma", code2);
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);

    // Creating a newer code replaces the previous live code for this conversation.
    await makeBtn.click();
    const code3 = await extractCode(dialog);
    createdCodes.push(code3);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();

    await pairBtn.click();
    await selectAgent(dialog, "Second desk");
    await makeBtn.click();
    const code4 = await extractCode(dialog);
    createdCodes.push(code4);
    expect(code4).not.toBe(code3);

    // Replaced code does nothing, while the newer code stays active.
    await phone.writes(ASHA, "Asha Verma", code3);
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);

    // Forged WhatsApp webhook signature is rejected and leaves the live code intact.
    expect(await postForgedWhatsApp(app.url, waId, ASHA, code4)).toBe(403);
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);

    // Privacy guard: pairing codes cannot be placed into drafts or follow-ups.
    await expect(
      app.call("inbox.draft", { thread_id: asha!.id, text: `Send ${code4}`, key: "pair-draft" }, ws),
    ).rejects.toThrow(/Leave the pairing code out/);
    await expect(
      app.call("inbox.follow_up", { thread_id: asha!.id, text: `Send ${code4}`, after_hours: 2 }, ws),
    ).rejects.toThrow(/Leave the pairing code out/);

    // Genuine signed redemption moves the direct chat once and updates the open dialog live.
    await phone.writes(ASHA, "Asha Verma", code4);
    await expect(dialog.getByRole("status")).toHaveText("Second desk now handles this chat.");
    await expect(dialog.getByText(code4)).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("combobox", { name: "Handled by" })).toContainText("Second desk");

    const after = await threadView();
    expect(after.thread.assigned_agent).toBe(secondDesk.id);
    expect(after.messages).toHaveLength(1);
    expect(after.follow_ups[0]?.state).toBe("stopped");
    expect((await pairingStatus()).agent_id).toBeNull();

    // One-time use: taking the chat back and resending the same code changes nothing.
    await app.call("inbox.assign", { thread_id: asha!.id, agent_id: firstDesk.id }, ws);
    await phone.writes(ASHA, "Asha Verma", code4);
    expect((await threadView()).thread.assigned_agent).toBe(firstDesk.id);
    expect((await threadView()).messages).toHaveLength(1);

    expect(phone.sent).toEqual([]);
    await expect(app.call("receipts.list", {}, ws)).resolves.toEqual([]);
    assertNotInDb(app.home, createdCodes);
  } finally {
    await phone.stop();
  }
});

test("stale or wrong context invalidates codes, redacts leaked codes, and keeps Telegram groups isolated", async ({
  app,
  page,
}) => {
  test.setTimeout(65_000);
  await blockExternal(page);
  const ws = await app.workspace("Pairing context checks");
  const otherWs = await app.workspace("Other pairing workspace");
  const firstDesk = (await app.call("agents.create", { name: "First desk" }, ws)) as AgentRow;
  const secondDesk = (await app.call("agents.create", { name: "Second desk" }, ws)) as AgentRow;
  const thirdDesk = (await app.call("agents.create", { name: "Third desk" }, ws)) as AgentRow;
  const retiringDesk = (await app.call("agents.create", { name: "Retiring desk" }, ws)) as AgentRow;
  const foreignAgent = (await app.call("agents.create", { name: "Foreign desk" }, otherWs)) as AgentRow;

  const phone = await standInPhone();
  const tg = await telegramStandIn();
  const createdCodes: string[] = [];
  try {
    await phone.connect((op, input) => app.call(op, input, ws), app.url);
    await phone.writes(ASHA, "Asha Verma", "Do you have seating inside?");
    await phone.writes(ROHAN, "Rohan Patel", "Do you have seating outside?");

    const waThreads = (await app.call("inbox.threads", { channel: "whatsapp" }, ws)) as ThreadRow[];
    const asha = waThreads.find((row) => row.person_name === "Asha Verma")!;
    const rohan = waThreads.find((row) => row.person_name === "Rohan Patel")!;
    await app.call("inbox.assign", { thread_id: asha.id, agent_id: firstDesk.id }, ws);

    const viewOf = (id: string) => app.call("inbox.thread", { id }, ws) as Promise<ThreadView>;
    const statusOf = (id: string) =>
      app.call("inbox.pairing", { thread_id: id }, ws) as Promise<PairingStatus>;

    // Stale reply_revision is refused once a newer message arrives.
    const earlier = await viewOf(asha.id);
    await phone.writes(ASHA, "Asha Verma", "Window table if possible.");
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: asha.id, reply_revision: earlier.reply_revision, agent_id: secondDesk.id },
        ws,
      ),
    ).rejects.toThrow(/conversation changed/i);

    // Wrong agent or workspace contexts are refused by the engine.
    const latest = await viewOf(asha.id);
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: asha.id, reply_revision: latest.reply_revision, agent_id: firstDesk.id },
        ws,
      ),
    ).rejects.toThrow(/already handles/i);
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: asha.id, reply_revision: latest.reply_revision, agent_id: foreignAgent.id },
        ws,
      ),
    ).rejects.toThrow(/active agent in this workspace/i);
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: asha.id, reply_revision: latest.reply_revision, agent_id: foreignAgent.id },
        otherWs,
      ),
    ).rejects.toThrow();

    await app.open(page, `/inbox?t=${asha.id}`, ws);
    await expect(page.locator("ol").getByText("Window table if possible.", { exact: true })).toBeVisible();
    const pairBtn = page.getByRole("button", { name: "Pair with an agent", exact: true });
    await pairBtn.click();
    const dialog = page.getByRole("dialog", { name: "Pair Asha Verma with an agent" });
    const makeBtn = dialog.getByRole("button", { name: "Make a pairing code", exact: true });

    // An agent archived after selection fails safely in the UI without issuing a code.
    await selectAgent(dialog, "Retiring desk");
    await app.call("agents.archive", { id: retiringDesk.id }, ws);
    await makeBtn.click();
    await expect(dialog.getByRole("alert")).toContainText("Choose an active agent in this workspace.");
    await expect(dialog.getByText(CODE_RE)).toHaveCount(0);

    // Wrong sender trying the code changes nothing and revokes the code for the real sender too.
    await selectAgent(dialog, "Second desk");
    await makeBtn.click();
    const wrongSenderCode = await extractCode(dialog);
    createdCodes.push(wrongSenderCode);
    await phone.writes(ROHAN, "Rohan Patel", wrongSenderCode);
    expect((await viewOf(asha.id)).thread.assigned_agent).toBe(firstDesk.id);
    expect((await viewOf(rohan.id)).thread.assigned_agent).toBeNull();
    await phone.writes(ASHA, "Asha Verma", wrongSenderCode);
    expect((await viewOf(asha.id)).thread.assigned_agent).toBe(firstDesk.id);
    await expect(dialog.getByRole("status")).toHaveText("This code is no longer active.", {
      timeout: 10_000,
    });

    // Sending a code inside a sentence redacts it before storage and invalidates the code.
    await makeBtn.click();
    const sentenceCode = await extractCode(dialog);
    createdCodes.push(sentenceCode);
    await phone.writes(ASHA, "Asha Verma", `Here is my code: ${sentenceCode}`);
    await expect(dialog.getByRole("status")).toHaveText("This code is no longer active.");
    expect((await viewOf(asha.id)).thread.assigned_agent).toBe(firstDesk.id);
    await phone.writes(ASHA, "Asha Verma", sentenceCode);
    expect((await viewOf(asha.id)).thread.assigned_agent).toBe(firstDesk.id);

    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(
      page.locator("ol").getByText("Here is my code: •••• •••• ••••", { exact: true }),
    ).toBeVisible();
    await expect(page.getByText(sentenceCode)).toHaveCount(0);

    // Reassigning the chat after issuing a code invalidates it via the target context stamp.
    await pairBtn.click();
    await selectAgent(dialog, "Second desk");
    await makeBtn.click();
    const staleStampCode = await extractCode(dialog);
    createdCodes.push(staleStampCode);
    await app.call("inbox.assign", { thread_id: asha.id, agent_id: thirdDesk.id }, ws);
    await phone.writes(ASHA, "Asha Verma", staleStampCode);
    expect((await viewOf(asha.id)).thread.assigned_agent).toBe(thirdDesk.id);
    expect((await statusOf(asha.id)).agent_id).toBeNull();
    await expect(dialog.getByRole("status")).toHaveText("This code is no longer active.", {
      timeout: 10_000,
    });
    await page.keyboard.press("Escape");

    // Telegram: group chats never offer pairing, and direct pairing keeps the sender's group chat untouched.
    tg.push({ chat: 7001, from: 7001, name: "Asha Verma", text: "Can I book a bouquet?" });
    tg.push({
      chat: -501,
      from: 7001,
      name: "Asha Verma",
      text: "@studio_bot hello everyone",
      group: true,
      title: "Neighbours",
    });
    const started = (await app.call(
      "connections.start",
      {
        connector: "telegram",
        config: { base_url: tg.url, long_poll_seconds: 0, poll_seconds: 5, timeout_seconds: 2 },
      },
      ws,
    )) as { connection_id: string };
    await app.call(
      "connections.finish",
      { connection_id: started.connection_id, values: { token: "123:fictional" } },
      ws,
    );
    const tgThreads = () => app.call("inbox.threads", { channel: "telegram" }, ws) as Promise<ThreadRow[]>;
    await expect.poll(async () => (await tgThreads()).length).toBe(2);
    const allTg = await tgThreads();
    const tgDirect = allTg.find((row) => !row.group_chat)!;
    const tgGroup = allTg.find((row) => row.group_chat)!;
    await app.call("inbox.assign", { thread_id: tgDirect.id, agent_id: firstDesk.id }, ws);
    await app.call("inbox.assign", { thread_id: tgGroup.id, agent_id: firstDesk.id }, ws);

    await page.goto(`${app.url}/inbox?t=${tgGroup.id}`);
    await expect(page.locator("ol").getByText("@studio_bot hello everyone", { exact: true })).toBeVisible();
    await expect(pairBtn).toHaveCount(0);
    expect(await statusOf(tgGroup.id)).toEqual({ available: false, agent_id: null, expires_at: null });
    const groupView = await viewOf(tgGroup.id);
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: tgGroup.id, reply_revision: groupView.reply_revision, agent_id: secondDesk.id },
        ws,
      ),
    ).rejects.toThrow(/direct Telegram or WhatsApp Business/i);

    await page.goto(`${app.url}/inbox?t=${tgDirect.id}`);
    await expect(pairBtn).toBeVisible();
    await pairBtn.click();
    await selectAgent(dialog, "Second desk");
    await makeBtn.click();
    const tgCode = await extractCode(dialog);
    createdCodes.push(tgCode);

    tg.push({
      chat: 7001,
      from: 7001,
      name: "Asha Verma",
      text: `/start ${tgCode.toLowerCase()}`,
    });
    await expect(dialog.getByRole("status")).toHaveText("Second desk now handles this chat.", {
      timeout: 15_000,
    });
    expect((await viewOf(tgDirect.id)).thread.assigned_agent).toBe(secondDesk.id);
    expect((await viewOf(tgDirect.id)).messages).toHaveLength(1);
    expect((await viewOf(tgGroup.id)).thread.assigned_agent).toBe(firstDesk.id);

    expect(phone.sent).toEqual([]);
    expect(tg.sent).toEqual([]);
    await expect(app.call("receipts.list", {}, ws)).resolves.toEqual([]);
    assertNotInDb(app.home, createdCodes);
  } finally {
    await Promise.all([phone.stop(), tg.stop()]);
  }
});

test("non-owner roles and non-vouching channels are denied sender pairing using isolated fixtures", async ({
  app,
  page,
  browser,
}) => {
  test.setTimeout(45_000);
  await blockExternal(page);
  const ws = await app.workspace("Pairing access checks");
  const firstDesk = (await app.call("agents.create", { name: "First desk" }, ws)) as AgentRow;
  const secondDesk = (await app.call("agents.create", { name: "Second desk" }, ws)) as AgentRow;

  const stand = await standIn();
  try {
    const started = (await app.call(
      "connections.start",
      {
        connector: "telegram",
        config: { base_url: stand.url, long_poll_seconds: 0, poll_seconds: 5, timeout_seconds: 2 },
      },
      ws,
    )) as { connection_id: string };
    await app.call(
      "connections.finish",
      { connection_id: started.connection_id, values: { token: "123:fixture" } },
      ws,
    );
    const list = () => app.call("inbox.threads", { channel: "telegram" }, ws) as Promise<ThreadRow[]>;
    await expect.poll(async () => (await list()).length).toBe(3);
    const meera = (await list()).find((row) => row.person_name === "Meera Iyer")!;
    await app.call("inbox.assign", { thread_id: meera.id, agent_id: firstDesk.id }, ws);

    // Owner creates a live code and closes the dialog so pending pairing state exists.
    await app.open(page, `/inbox?t=${meera.id}`, ws);
    await page.getByRole("button", { name: "Pair with an agent", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Pair Meera Iyer with an agent" });
    await selectAgent(dialog, "Second desk");
    await dialog.getByRole("button", { name: "Make a pairing code", exact: true }).click();
    const ownerCode = await extractCode(dialog);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(
      page.getByText("A pairing code for Second desk is waiting to be used.", { exact: true }),
    ).toBeVisible();

    const meeraView = (await app.call("inbox.thread", { id: meera.id }, ws)) as ThreadView;
    const member = await pairMember(app, ws);
    const viewer = await pairViewer(app, ws);
    for (const actor of [member, viewer]) {
      await expect(actor.call("inbox.pairing", { thread_id: meera.id }, ws)).rejects.toThrow(
        /owner|does not allow|access|permission/i,
      );
      await expect(
        actor.call(
          "inbox.pair_start",
          { thread_id: meera.id, reply_revision: meeraView.reply_revision, agent_id: secondDesk.id },
          ws,
        ),
      ).rejects.toThrow(/owner|does not allow|access|permission/i);
      await expect(actor.call("inbox.pair_cancel", { thread_id: meera.id }, ws)).rejects.toThrow(
        /owner|does not allow|access|permission/i,
      );
    }

    // A paired member can read the direct thread but never sees pairing controls or pending status.
    const memberPage = await browser.newPage();
    try {
      await blockExternal(memberPage);
      await memberPage.addInitScript(
        ([host, workspace]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
          sessionStorage.setItem("chausar.window-workspace." + host, workspace);
        },
        [new URL(app.url).host, ws] as const,
      );
      await memberPage.goto(`${app.url}/#token=${member.token}`);
      await expect(memberPage.locator("main").first()).toBeVisible();
      await memberPage.goto(`${app.url}/inbox?t=${meera.id}`);
      await expect(
        memberPage.locator("ol").getByText("Hi! Can I move my cleaning from Thursday to Friday morning?", {
          exact: true,
        }),
      ).toBeVisible();
      await expect(memberPage.getByRole("button", { name: "Pair with an agent", exact: true })).toHaveCount(
        0,
      );
      await expect(memberPage.getByRole("button", { name: "Cancel this code", exact: true })).toHaveCount(0);
      await expect(memberPage.getByText(/pairing code/i)).toHaveCount(0);
      await expect(memberPage.getByText(ownerCode)).toHaveCount(0);
    } finally {
      await memberPage.context().close();
    }

    // Unauthorized role attempts leave the owner's live code undisturbed.
    expect((await app.call("inbox.pairing", { thread_id: meera.id }, ws)) as PairingStatus).toMatchObject({
      available: true,
      agent_id: secondDesk.id,
      expires_at: expect.any(Number),
    });

    // Non-vouching email channel (isolated Gmail fixture) never offers pairing.
    const gmailAccount = `con_${ws}`;
    mailbox(app, ws, gmailAccount);
    const gmailMsg = await lostEmail(app, ws, "gmail", gmailAccount);
    await page.goto(`${app.url}/inbox?t=${gmailMsg.thread_id}`);
    await expect(
      page.locator("ol").getByText("Let’s meet at the agreed time.", { exact: true }),
    ).toBeVisible();
    await expect(page.getByRole("button", { name: "Pair with an agent", exact: true })).toHaveCount(0);
    expect((await app.call("inbox.pairing", { thread_id: gmailMsg.thread_id }, ws)) as PairingStatus).toEqual(
      {
        available: false,
        agent_id: null,
        expires_at: null,
      },
    );
    const gmailView = (await app.call("inbox.thread", { id: gmailMsg.thread_id }, ws)) as ThreadView;
    await expect(
      app.call(
        "inbox.pair_start",
        { thread_id: gmailMsg.thread_id, reply_revision: gmailView.reply_revision, agent_id: secondDesk.id },
        ws,
      ),
    ).rejects.toThrow(/direct Telegram or WhatsApp Business/i);

    expect(stand.sent).toEqual([]);
    const receipts = (await app.call("receipts.list", {}, ws)) as { id: string }[];
    expect(receipts.map((r) => r.id)).toEqual([`receipt_${gmailMsg.id}`]);
    assertNotInDb(app.home, [ownerCode]);
  } finally {
    stand.server.close();
  }
});

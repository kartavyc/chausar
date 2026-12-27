import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { InboxMessage } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { mailbox } from "./mock-gmail";

// Real local draft, no dispatch, provider or vault. Simulate a missing receipt response.
async function lost(app: Stage, ws: string) {
  mailbox(app, ws, "con_" + ws);
  const m = (await app.call(
    "inbox.draft",
    {
      channel: "gmail",
      to: "candidate@example.test",
      subject: "Interview time",
      text: "Let’s meet at the agreed time.",
      key: "fixture",
    },
    ws,
  )) as InboxMessage;
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    db.prepare("UPDATE inbox_outbox SET state='uncertain', receipt_id='fixture' WHERE id=?").run(m.id);
    db.prepare("UPDATE inbox_messages SET meta=json_set(meta,'$.message_id',?) WHERE id=?").run(
      "<" + m.id + "@example.invalid>",
      m.id,
    );
  } finally {
    db.close();
  }
  return m;
}

test("an owner can check a delayed Gmail send without losing their draft or retrying delivery", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Interview scheduling");
  const m = await lost(app, ws);
  const other = await app.workspace("Another business");
  const attempts: string[] = [];
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const msg = JSON.parse(String(raw));
        if (["inbox.check_sent", "inbox.send", "gmail.send", "inbox.check_gmail"].includes(msg.op))
          attempts.push(msg.op);
        if (msg.op !== "inbox.check_gmail") return host.send(raw);
        expect(msg.input).toEqual({ message_id: m.id });
        if (attempts.length === 1) {
          socket.send(JSON.stringify({ id: msg.id, error: { code: "uncertain", message: "Not indexed" } }));
        } else {
          db.prepare("UPDATE inbox_outbox SET state='sent' WHERE id=?").run(m.id);
          socket.send(JSON.stringify({ id: msg.id, ok: { ...m, delivery: "sent" } }));
        }
      });
      host.onMessage((raw) => socket.send(raw));
    });
    const path = "/inbox?t=" + m.thread_id;
    await app.open(page, path, ws);
    const button = page.getByRole("button", { name: "Check Sent", exact: true });
    await expect(button).toBeVisible();
    expect(attempts).toEqual([]);
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await reply.fill("My unsent notes");
    await button.focus();
    await page.keyboard.press("Enter");
    await expect(page.getByText(/No exact match yet/)).toBeVisible();
    await expect(reply).toHaveValue("My unsent notes");
    await expect(page.getByText("Gmail Sent · office@example.invalid")).toBeVisible();
    await page.screenshot({ path: info.outputPath("sent-check.png") });
    await button.click();
    await expect(button).toHaveCount(0);
    await expect(reply).toHaveValue("My unsent notes");
    await app.open(page, path, other);
    await expect(page.getByText(/Another business/).first()).toBeVisible();
    await expect(page.getByText(/office@example.invalid/)).toHaveCount(0);
    await expect(page.getByText(/agreed time/)).toHaveCount(0);
    await expect(button).toHaveCount(0);
    expect(attempts).toEqual(["inbox.check_gmail", "inbox.check_gmail"]);
  } finally {
    db.close();
  }
});

test("a phone shows the original sender and never uses a legacy Gmail check", async ({ app, page }, info) => {
  const ws = await app.workspace("Interview follow-up");
  const m = await lost(app, ws);
  let legacy = false;
  const attempts: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    const operations = new Set<string>();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.op === "system.operations") operations.add(msg.id);
      if (["inbox.check_gmail", "inbox.check_sent", "inbox.send", "gmail.send"].includes(msg.op))
        attempts.push(msg.op);
      host.send(raw);
    });
    host.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (legacy && operations.delete(msg.id) && Array.isArray(msg.ok)) {
        msg.ok = msg.ok.filter((op: { name: string }) => op.name !== "inbox.check_gmail");
        socket.send(JSON.stringify(msg));
      } else socket.send(raw);
    });
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/inbox?t=" + m.thread_id, ws);
  await expect(page.getByRole("button", { name: "Check Sent", exact: true })).toBeVisible();
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi", scheme: "dark" }));
  });
  await page.reload();
  const check = page.getByRole("button", { name: "भेजे गए ईमेल जाँचें", exact: true });
  await expect(check).toBeVisible();
  await check.scrollIntoViewIfNeeded();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("sent-phone-hi.png") });
  legacy = true;
  await page.reload();
  await expect(page.getByText(/भेजे गए संदेशों का फ़ोल्डर जाँचें/)).toBeVisible();
  await expect(check).toHaveCount(0);
  expect(attempts).toEqual([]);
});

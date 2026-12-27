import { createHash } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import { expect, test, type Stage } from "./fixtures";
import { mailbox } from "./mock-gmail";
import { lostEmail } from "./uncertain-email";

// Stage a provider-confirmed receipt in the isolated home. There is no
// account credential and no request is made to a mail service.
async function accepted(app: Stage, ws: string) {
  const account = "con_" + ws;
  mailbox(app, ws, account);
  const m = await lostEmail(app, ws, "gmail", account);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=5000");
    const identity = { id: "office", name: "Office", email: "office@example.invalid" };
    const binding = createHash("sha256")
      .update(
        JSON.stringify([
          account,
          "gmail",
          identity,
          null,
          "oauth",
          app.url,
          null,
          null,
          null,
          null,
          null,
          null,
          null,
        ]),
      )
      .digest("hex");
    db.prepare(
      "UPDATE receipts SET state='confirmed',request=json_set(request,'$.mailbox',?,'$.connection_id',?),response=? WHERE id=?",
    ).run(binding, account, JSON.stringify({ id: "sent", thread: "provider-thread" }), "receipt_" + m.id);
    db.prepare("UPDATE inbox_messages SET external_id='sent' WHERE id=?").run(m.id);
    db.prepare("UPDATE inbox_outbox SET state='sent' WHERE id=?").run(m.id);
    db.prepare(
      "UPDATE inbox_threads SET state='waiting',waiting_on=?,external_thread='provider-thread' WHERE id=?",
    ).run(m.id, m.thread_id);
  } finally {
    db.close();
  }
  return m;
}

test("a direct Gmail watch survives reload and can be stopped in Hindi without sending", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Review desk");
  const m = await accepted(app, ws);
  const path = "/inbox?t=" + m.thread_id;
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await app.open(page, path, ws);
  await button("Watch for a reply").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("office@example.invalid");
  await expect(dialog).toContainText("candidate@example.test");
  await expect(dialog).toContainText("Interview time");
  await dialog.getByRole("radio", { name: "Clear approval" }).click();
  await expect(dialog).toContainText("grants no permissions");
  await dialog.locator("input[type=datetime-local]").fill("2020-01-01T10:00");
  await expect(button("Start watching")).toHaveAttribute("aria-disabled", "true");
  await button("In two days").click();
  await button("Start watching").click();
  await expect(button("Stop watching and remove reminder")).toBeVisible();
  await expect(button("Change reminder")).toHaveCount(0);
  await page.reload();
  await expect(page.getByText("Watching for a reply", { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  const stop = button("नज़र रखना बंद करें और रिमाइंडर हटाएँ");
  await expect(stop).toBeVisible();
  await expect(page.getByText(/स्पष्ट मंज़ूरी/)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await stop.click();
  await expect(page.getByText("नज़र रखना बंद कर दिया", { exact: true })).toBeVisible();
  await expect(button("जवाब पर नज़र रखें")).toBeVisible();
  const view = await app.call("inbox.thread", { id: m.thread_id }, ws);
  expect(view).toMatchObject({
    thread: { remind_at: null },
    reply_watches: [{ kind: "approval", state: "stopped", message_id: m.id }],
    follow_ups: [],
  });
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"), { readOnly: true });
  try {
    expect(db.prepare("SELECT count(*) AS n FROM receipts WHERE workspace_id=?").get(ws)?.n).toBe(1);
  } finally {
    db.close();
  }
});

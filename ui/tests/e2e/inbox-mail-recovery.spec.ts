import type { ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail } from "./mail-organization-fixture";
import { standInMail } from "./mail-stand-in";

test("an unfinished email survives power loss in a fresh window and stays gone after discard", async ({
  app,
  page,
  browser,
}, info) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Saffron Stationery");
  const mailbox = await standInMail();
  try {
    const address = "desk@stationery.test";
    const { connection_id: id } = (await app.call(
      "connections.start",
      {
        connector: "mail",
        config: { plain: true, poll_seconds: 5 },
        values: mailbox.values(address),
      },
      ws,
    )) as { connection_id: string };
    await expect
      .poll(() => app.call("connections.get", { id }, ws))
      .toMatchObject({ last_used_at: expect.any(Number) });
    const subject = "Quote for school diaries";
    mailbox.receive(
      [
        "From: office@school.test",
        "To: " + address,
        "Subject: " + subject,
        "Message-ID: <diaries-31@school.test>",
        "Date: " + new Date().toUTCString(),
        "",
        "Could you revise the quote to 120 diaries?",
        "",
      ].join("\n"),
    );
    const { thread } = await filedEmail(app, ws, id, subject);
    const path = "/inbox?t=" + thread.id;
    const text = "We can have 120 diaries ready by Friday. क्या शुक्रवार ठीक है?";
    const saved = "Saved on this computer. Nothing sent.";
    const restored = "Unfinished reply restored. Check it before sending.";
    const reply = { name: "Reply", exact: true } as const;
    await app.open(page, path, ws);
    await page.getByRole("textbox", reply).fill(text);
    await expect(page.getByText(saved, { exact: true })).toBeVisible();
    // Kill the engine before unloading the editor. A fresh browser context
    // has no access to the previous window's composer state or local storage.
    await app.kill();
    await page.close();
    await app.restart();
    const reopened = await browser.newPage();
    try {
      await app.open(reopened, path, ws);
      const editor = reopened.getByRole("textbox", reply);
      await expect(reopened.getByText(restored, { exact: true })).toBeVisible();
      await expect(editor).toHaveValue(text);
      await reopened.screenshot({ path: info.outputPath("recovered-reply.png") });
      const discard = { name: "Discard unsaved reply", exact: true } as const;
      await reopened.getByRole("button", discard).click();
      await reopened.getByRole("dialog").getByRole("button", discard).click();
      await expect(editor).toHaveValue("");
      await reopened.reload();
      await expect(editor).toHaveValue("");
      await expect(reopened.getByText(restored, { exact: true })).toHaveCount(0);
      const view = (await app.call("inbox.thread", { id: thread.id }, ws)) as ThreadView;
      expect(view.messages.filter((m) => m.direction === "out")).toHaveLength(0);
      expect(mailbox.sent).toHaveLength(0);
    } finally {
      await reopened.close();
    }
  } finally {
    await mailbox.stop();
  }
});

import type { Page } from "@playwright/test";
import type { ThreadView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { filedEmail } from "./mail-organization-fixture";
import { standInMail, type StandInMail } from "./mail-stand-in";

async function receiveQuote(app: Stage, ws: string, mailbox: StandInMail) {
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
  return { thread, path };
}

for (const language of ["en", "hi"]) {
  test(
    "an unfinished email survives power loss in a fresh window and stays gone after discard in " + language,
    async ({ app, page, browser }, info) => {
      test.setTimeout(60_000);
      const hi = language === "hi";
      const localize = async (window: Page) => {
        if (hi) {
          await window.setViewportSize({ width: 410, height: 830 });
          await window.addInitScript(() =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
          );
        }
      };
      await localize(page);
      const ws = await app.workspace("Saffron Stationery");
      const mailbox = await standInMail();
      try {
        const { thread, path } = await receiveQuote(app, ws, mailbox);
        const text = "We can have 120 diaries ready by Friday. क्या शुक्रवार ठीक है?";
        const saved = hi
          ? "इस कंप्यूटर पर सहेजा गया। कुछ भी नहीं भेजा गया।"
          : "Saved on this computer. Nothing sent.";
        const restored = hi
          ? "अधूरा जवाब वापस मिल गया। भेजने से पहले जाँच लें।"
          : "Unfinished reply restored. Check it before sending.";
        const reply = { name: hi ? "जवाब दें" : "Reply", exact: true } as const;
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
          await localize(reopened);
          await app.open(reopened, path, ws);
          const editor = reopened.getByRole("textbox", reply);
          await expect(reopened.getByText(restored, { exact: true })).toBeVisible();
          await expect(editor).toHaveValue(text);
          await expect(
            reopened.getByPlaceholder(hi ? "किसी और को भी भेजें (वैकल्पिक)" : "Copy someone else (optional)"),
          ).toBeVisible();
          expect(await reopened.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
            true,
          );
          await reopened.screenshot({ path: info.outputPath("recovered-reply.png") });
          const discard = { name: hi ? "जवाब हटाएँ" : "Discard reply", exact: true } as const;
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
    },
  );
}

test("a refused email stays in the outbox without trapping the next reply", async ({ app, page }, info) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Saffron Stationery");
  const mailbox = await standInMail(undefined, true);
  try {
    const { thread, path } = await receiveQuote(app, ws, mailbox);
    await app.open(page, path, ws);
    const editor = page.getByRole("textbox", { name: "Reply", exact: true });
    const saved = page.getByText("Saved on this computer. Nothing sent.", { exact: true });
    const original = "Friday works for us.";
    await editor.fill(original);
    await expect(saved).toBeVisible();
    await page.getByRole("button", { name: "Send", exact: true }).click();
    const outgoing = async () =>
      ((await app.call("inbox.thread", { id: thread.id }, ws)) as ThreadView).messages.filter(
        (m) => m.direction === "out",
      );
    await expect.poll(outgoing).toMatchObject([{ text: original, delivery: "failed" }]);
    await expect(editor).toHaveValue("");
    await expect(page.getByText(original, { exact: true })).toBeVisible();
    await expect(
      page
        .getByText("The mail service rejected a recipient. Check the email addresses. Nothing was sent.", {
          exact: true,
        })
        .first(),
    ).toBeVisible();
    await page.screenshot({ path: info.outputPath("refused-email.png") });
    const updated = "We can also deliver on Saturday.";
    await editor.fill(updated);
    await expect(saved).toBeVisible();
    await page.reload();
    await expect(editor).toHaveValue(updated);
    await expect(page.getByText(/Another reply or draft changed/)).toHaveCount(0);
    expect(await outgoing()).toMatchObject([{ text: original, delivery: "failed" }]);
    expect(mailbox.sent).toHaveLength(0);
  } finally {
    await mailbox.stop();
  }
});

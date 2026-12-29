import { expect, test } from "./fixtures";
import { filedEmail } from "./mail-organization-fixture";
import { standInMail } from "./mail-stand-in";

test("Reply all adds only visible peers to an owner's Cc reply, then waits for the exact review", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Workshop");
  const box = await standInMail();
  const sender = "shop@example.test";
  const to = "meera@example.test";
  const subject = "Delivery";
  const typed = "accounts@example.test";
  const peer = "clerk@example.test";
  try {
    const { connection_id } = (await app.call(
      "connections.start",
      {
        connector: "mail",
        config: { plain: true, poll_seconds: 5 },
        values: box.values(sender),
      },
      ws,
    )) as { connection_id: string };
    await expect
      .poll(() => app.call("connections.get", { id: connection_id }, ws))
      .toMatchObject({ last_used_at: expect.any(Number) });
    box.receive(
      [
        "From: " + to,
        "To: " + sender + ", " + typed,
        "Cc: " + to + ", " + peer,
        "Bcc: private@example.test",
        "Subject: " + subject,
        "Message-ID: <delivery@example.test>",
        "Date: " + new Date().toUTCString(),
        "",
        "Can we collect on Friday?",
        "",
      ].join("\n"),
    );
    const { thread } = await filedEmail(app, ws, connection_id, subject);
    await app.open(page, "/inbox?t=" + thread.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const cc = page.getByRole("textbox", { name: "Cc", exact: true });
    const toggle = button("Reply all");
    await expect(cc).toHaveValue("");
    await cc.fill(typed);
    await toggle.click();
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
    await expect(cc).toHaveValue(typed + ", " + peer);
    await toggle.click();
    await expect(cc).toHaveValue(typed);
    await toggle.click();
    await page.getByRole("textbox", { name: "Reply", exact: true }).fill("Friday is fine.");
    await button("Review email with Cc").click();
    const review = page.getByRole("dialog", { name: "Review draft" });
    for (const value of [sender, to, typed + ", " + peer, "Re: Delivery", "Friday is fine."])
      await expect(review).toContainText(value);
    await expect(review).not.toContainText("private@example.test");
    expect(box.sent).toHaveLength(0);
    await page.reload();
    await button("Review draft").click();
    await expect(review).toContainText(typed + ", " + peer);
    expect(box.sent).toHaveLength(0);
    await button("Send email with Cc").click();
    await expect.poll(() => box.sent.length).toBe(1);
    expect(box.sent[0]).toMatchObject({ from: sender, to: [to, typed, peer] });
    expect(box.sent[0]!.data).toContain("In-Reply-To: <delivery@example.test>");
    await expect(cc).toHaveValue("");
  } finally {
    await box.stop();
  }
});

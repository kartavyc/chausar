import type { File, ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail } from "./mail-organization-fixture";
import { standInMail } from "./mail-stand-in";

test("owner reopens a signed IMAP reply, replaces a stale attachment and confirms only the reviewed recipient", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Print workshop");
  const call = (op: string, input: object) => app.call(op, input, ws);
  const desk = await standInMail();
  const other = await standInMail();
  try {
    const from = "quotes@workshop.test";
    const to = "orders@bookshop.test";
    const cc = "accounts@bookshop.test";
    const connect = async (box: typeof desk, address: string) => {
      const { connection_id } = (await call("connections.start", {
        connector: "mail",
        config: { plain: true, poll_seconds: 5 },
        values: box.values(address),
      })) as { connection_id: string };
      return connection_id;
    };
    const connection = await connect(desk, from);
    const alternate = await connect(other, "sales@workshop.test");
    // The first IMAP poll establishes a baseline. Only later arrivals are filed.
    await expect
      .poll(() => call("connections.get", { id: connection }))
      .toMatchObject({
        last_used_at: expect.any(Number),
      });
    const subject = "Print order";
    const parent = "<order-42@bookshop.test>";
    desk.receive(
      [
        "From: " + to,
        "To: " + from,
        "Cc: " + cc,
        "Subject: " + subject,
        "Message-ID: " + parent,
        "Date: " + new Date().toUTCString(),
        "",
        "Please quote for the catalogues.",
        "",
      ].join("\n"),
    );
    const { thread } = await filedEmail(app, ws, connection, subject);
    const read = () => call("inbox.thread", { id: thread.id }) as Promise<ThreadView>;
    const path = "Quotes/Print.txt";
    const original = "100 catalogues";
    const revised = "120 catalogues";
    const file = (await call("files.write", { path, text: original })) as File;
    await app.open(page, "/inbox?t=" + thread.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await expect(page.getByText(`From ${from} to ${to}`, { exact: true })).toBeVisible();
    const signature = "Workshop team";
    const body = "Here is the first estimate.";
    await reply.fill(body);
    await button("Saved replies").click();
    await button("Business signature").click();
    await page.getByLabel("Signature text").fill(signature);
    await button("Save for team").click();
    await expect(page.getByRole("checkbox", { name: "Include business signature" })).toBeChecked();
    await button("Add to reply").click();

    const review = page.getByRole("dialog", { name: "Review files" });
    const confirm = review.getByRole("button", { name: "Send with files" });
    const saveAndReopen = async (words: string, contents: string, version: number) => {
      await expect(reply).toHaveValue(words + "\n\n" + signature);
      await button("Attach a file").click();
      const picker = page.getByRole("dialog", { name: "Attach a file" });
      await expect(picker).toContainText(to);
      await picker.getByLabel("Search by name or contents").fill(file.name);
      await picker.getByRole("button", { name: /Print\.txt/ }).click();
      await expect(picker).toContainText(contents);
      await button("Attach this version").click();
      await button("Save as draft").click();
      await expect(reply).toHaveValue("");
      await page.reload();
      const row = page.getByRole("listitem").filter({ hasText: words });
      await row.getByRole("button", { name: "Review files" }).click();
      for (const value of [from, to, "Re: " + subject, words, signature, path, "Version " + version])
        await expect(review).toContainText(value);
      // A direct reply must never silently include the incoming Cc.
      await expect(review).not.toContainText(cc);
      await expect(confirm).toBeEnabled();
      expect(desk.sent).toHaveLength(0);
      expect(other.sent).toHaveLength(0);
    };

    await saveAndReopen(body, original, 1);
    const saved = await read();
    const draft = saved.messages.find((m) => m.direction === "out")!;
    expect(draft).toMatchObject({
      author: "owner",
      delivery: "draft",
      text: body + "\n\n" + signature,
      meta: { expect: [{ id: file.id, version: 1, sha256: file.sha256 }] },
    });
    await expect(
      call("inbox.send", {
        draft_id: draft.id,
        from: { connection_id: alternate },
        key: "wrong-mailbox",
      }),
    ).rejects.toThrow(/account differs/);
    await call("files.write", { path, text: revised, expect_version: file.version });
    await expect(review).toContainText("This file changed. Copy the text");
    await expect(confirm).toBeDisabled();
    // Even a client that missed the live change cannot send the saved version.
    await expect(
      call("inbox.send", {
        draft_id: draft.id,
        thread_id: thread.id,
        route: saved.route,
        reply_revision: saved.reply_revision,
        key: "draft:" + draft.id,
        text: draft.text,
        subject: draft.subject,
        files: [file.id],
        expect: [{ id: file.id, name: file.name, path, version: file.version, sha256: file.sha256 }],
      }),
    ).rejects.toThrow(/selected files or their sharing restrictions changed/);
    expect(await call("receipts.list", {})).toEqual([]);
    expect(desk.sent).toHaveLength(0);
    await button("Copy text only").click();
    await expect(reply).toHaveValue(draft.text);
    await expect(button("Remove Print.txt from reply")).toHaveCount(0);
    const final = "Here is the revised estimate.";
    const text = final + "\n\n" + signature;
    await reply.fill(text);
    await saveAndReopen(final, revised, 2);
    await confirm.click();
    await expect.poll(() => desk.sent.length).toBe(1);
    const sent = desk.sent[0]!;
    expect(sent.from).toBe(from);
    expect(sent.to).toEqual([to]);
    expect(sent.data).toContain("From: <" + from + ">");
    expect(sent.data).toContain("To: <" + to + ">");
    expect(sent.data).toContain("In-Reply-To: " + parent);
    expect(sent.data).toContain("Subject: Re: " + subject);
    expect(sent.data).not.toMatch(/^(Cc|Bcc|Auto-Submitted):/im);
    expect(sent.data).not.toContain(cc);
    expect(sent.data).toContain(text.replaceAll("\n", "\r\n"));
    expect(sent.data).not.toContain(body);
    expect(sent.data).toContain(`Content-Disposition: attachment; filename="${file.name}"`);
    expect(sent.data).toContain("\r\n\r\n" + revised + "\r\n--");
    expect(sent.data).not.toContain(original);
    await page.reload();
    await expect(
      page.getByRole("listitem").filter({ hasText: final }).getByText("Sent", { exact: true }),
    ).toBeVisible();
    const result = await read();
    expect(result.thread.connection_id).toBe(connection);
    const delivered = result.messages.filter((m) => m.delivery === "sent");
    expect(delivered).toMatchObject([
      { thread_id: thread.id, author: "owner", text, receipt_id: expect.any(String) },
    ]);
    expect(await call("receipts.list", {})).toMatchObject([
      { id: delivered[0]!.receipt_id, state: "confirmed", attempts: 1 },
    ]);
    expect(desk.sent).toHaveLength(1);
    expect(other.sent).toHaveLength(0);
  } finally {
    await Promise.all([desk.stop(), other.stop()]);
  }
});

import type { BrowserContext } from "@playwright/test";
import type { ThreadView } from "../../src/contracts";
import { linkComputer } from "./computers";
import { expect, test } from "./fixtures";
import { collection, formattedMailbox, invoice, quote, revised } from "./formatted-mail-fixture";
import { filedEmail } from "./mail-organization-fixture";

async function blockOutside(context: BrowserContext, origin: string) {
  const outside: string[] = [];
  await context.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === origin) return route.continue();
    outside.push(url.href);
    return route.abort();
  });
  await context.routeWebSocket(
    (url) => url.host !== new URL(origin).host,
    (socket) => {
      outside.push(socket.url());
      return socket.close();
    },
  );

  return outside;
}

test("reads only the selected IMAP email and its inline picture, keeping plain text available", async ({
  app,
  page,
  context,
}) => {
  test.setTimeout(45_000);
  const workspace = await app.workspace("Shop orders");
  const outside = await blockOutside(context, app.url);
  const mailbox = await formattedMailbox();
  try {
    const connection = await mailbox.connect(app, workspace);
    const order = await filedEmail(app, workspace, connection, invoice.subject);
    const pickup = await filedEmail(app, workspace, connection, collection.subject);
    expect(order.message.text.trim()).toBe(invoice.text);
    const viewer = await linkComputer(app, workspace, "viewer");
    const refused = await page.request.post(app.url + "/api/op/inbox.formatted_mail", {
      headers: { authorization: "Bearer " + viewer.token, "x-chausar-workspace": workspace },
      data: { thread_id: order.thread.id, message_id: order.message.id },
    });
    expect(await refused.json()).toMatchObject({ error: { code: "denied" } });

    await app.open(page, "/inbox?t=" + order.thread.id, workspace);
    const original = page.getByRole("list", { name: "Messages" }).getByText(invoice.text, { exact: true });
    const open = page.getByRole("button", { name: "View formatted email" });
    await expect(original).toBeVisible();
    await expect(open).toBeEnabled();
    expect(mailbox.reads).toEqual([]);

    await open.press("Enter");
    const dialog = page.getByRole("dialog", { name: "Formatted email" });
    await expect(dialog.getByText(/Links are inactive/)).toBeVisible();
    const article = dialog.getByRole("article");
    await expect(article.getByRole("heading", { name: "बिल & सामान" })).toBeVisible();
    await expect(article.locator("strong")).toHaveText("₹450");
    await expect(article.locator("em")).toHaveText("due Friday");
    await expect(article).toContainText("Two boxes");
    await expect(article.getByText("View order")).toBeVisible();
    await expect(article.locator("a, script, style, form, iframe, [onclick], [onload]")).toHaveCount(0);
    expect(await article.innerHTML()).not.toMatch(/tracker\.invalid|Private form|window\.print|cid:/);
    await expect(article.locator("img")).toHaveCount(1);
    const stamp = article.getByRole("img", { name: "Shop stamp" });
    await expect(stamp).toBeVisible();
    await expect(stamp).toHaveAttribute("src", /^data:image\/png;base64,iVBORw0KGgo/);
    await expect(stamp).toHaveJSProperty("naturalWidth", 24);
    await expect(stamp).toHaveJSProperty("naturalHeight", 12);
    expect(mailbox.reads).toEqual(["1:metadata", "1:1.1.2", "1:1.2"]);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(original).toBeVisible();

    // A changed Content-ID in the last IMAP answer must invalidate the whole preview.
    mailbox.state.changeStamp = true;
    await open.click();
    await expect(dialog.getByRole("alert")).toContainText("Couldn’t read the original email");
    await expect(article).toHaveCount(0);
    expect(mailbox.reads.slice(3)).toEqual(["1:metadata", "1:1.1.2", "1:1.2"]);
    await page.keyboard.press("Escape");
    await expect(original).toBeVisible();

    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.goto(app.url + "/inbox?t=" + pickup.thread.id);
    const plain = page
      .getByRole("list", { name: "संदेश", exact: true })
      .getByText(collection.text, { exact: true });
    await expect(plain).toBeVisible();
    await page.getByRole("button", { name: "ईमेल फ़ॉर्मैट के साथ देखें" }).click();
    const fallback = page.getByRole("dialog", { name: "फ़ॉर्मैट के साथ ईमेल" });
    await expect(fallback.getByRole("status")).toContainText("बातचीत में सादा टेक्स्ट पढ़ें");
    await expect(fallback.locator("article, img")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(plain).toBeVisible();
    expect(mailbox.reads.slice(6)).toEqual(["2:metadata"]);
    const saved = await app.call("inbox.thread", { id: order.thread.id }, workspace);
    expect(saved).toMatchObject({ messages: [order.message] });
    expect(JSON.stringify(saved)).not.toMatch(/tracker\.invalid|iVBORw0KGgo|बिल & सामान/);
    expect(mailbox.unexpected).toEqual([]);
    expect(outside).toEqual([]);
  } finally {
    await mailbox.stop();
  }
});

test("review a threaded invoice, then find the one accepted reply after the SMTP connection drops", async ({
  app,
  page,
  context,
}) => {
  test.setTimeout(75_000);
  const ws = await app.workspace("Invoice desk");
  const outside = await blockOutside(context, app.url);
  const mailbox = await formattedMailbox("reply");
  try {
    const connection = await mailbox.connect(app, ws);
    const { thread } = await filedEmail(app, ws, connection, quote.subject);
    const read = () => app.call("inbox.thread", { id: thread.id }, ws) as Promise<ThreadView>;
    const view = await read();
    const from = "desk@example.invalid";
    const to = "orders@shop.invalid";
    const cc = "clerk@shop.invalid";
    const text = "बिल मिल गया। धन्यवाद। Thank you.";
    const subject = "Re: " + revised.subject;
    expect(view.messages.map((m) => m.subject)).toEqual([quote.subject, revised.subject]);
    expect(view.reply_to).toBe(to);
    expect(view.reply_copies).toMatchObject({
      sender: from,
      message_id: view.messages[1]!.id,
      subject,
      addresses: [cc, "omitted@shop.invalid"],
    });
    expect(JSON.stringify(view.messages)).not.toMatch(/tracker\.invalid|iVBORw0KGgo|private@|omitted@/);

    await app.open(page, "/inbox?t=" + thread.id, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const message = page
      .getByRole("list", { name: "Messages" })
      .getByRole("listitem")
      .filter({ hasText: revised.text });
    await message.getByRole("button", { name: "View formatted email" }).click();
    const formatted = page.getByRole("dialog", { name: "Formatted email" });
    await expect(formatted.getByRole("heading", { name: "बिल & सामान" })).toBeVisible();
    await expect(formatted.getByRole("img", { name: "Shop stamp" })).toHaveJSProperty("naturalWidth", 24);
    await page.keyboard.press("Escape");
    await button("Look up downloadable attachments").click();
    await expect(button("Download invoice.pdf, MIME part 2")).toBeEnabled();
    expect(mailbox.reads).toEqual(["2:metadata", "2:1.1.2", "2:1.2", "2:metadata"]);
    if (process.platform === "darwin") {
      await button("Preview invoice.pdf, MIME part 2").click();
      const pdf = page.getByRole("dialog", { name: "invoice.pdf" });
      await expect(pdf.getByText("Page 1 of 2")).toBeVisible({ timeout: 15_000 });
      await expect(pdf.getByRole("img")).toHaveAttribute("src", /^data:image\/png;base64,iVBOR/);
      await page.keyboard.press("Escape");
      expect(mailbox.reads.slice(4)).toEqual(["2:metadata", "2:2"]);
    }

    const copies = page.getByRole("textbox", { name: "Cc", exact: true });
    await expect(copies).toHaveValue("");
    await button("Reply all").click();
    await expect(copies).toHaveValue(cc + ", omitted@shop.invalid");
    await copies.fill(cc);
    await page.getByRole("textbox", { name: "Reply", exact: true }).fill(text);
    await button("Review email with Cc").click();
    const review = page.getByRole("dialog", { name: "Review draft" });
    await review.getByText("Original email (not included in your reply)").click();
    await expect(review.getByRole("blockquote")).toHaveText(revised.text);
    for (const value of [from, to, cc, text, subject, "No attachments"])
      await expect(review).toContainText(value);
    await expect(review).not.toContainText("omitted@");
    const saved = await read();
    const draft = saved.messages.find((m) => m.delivery === "draft")!;
    const { owner_cc, cc_review } = draft.meta as { owner_cc: object; cc_review: string };
    const request = {
      key: "draft:" + draft.id,
      thread_id: thread.id,
      draft_id: draft.id,
      text,
      subject,
      route: saved.route,
      reply_revision: saved.reply_revision,
      owner_cc: { ...owner_cc, review: cc_review },
    };
    await expect(
      app.call(
        "inbox.send",
        { ...request, owner_cc: { ...request.owner_cc, addresses: "omitted@shop.invalid" } },
        ws,
      ),
    ).rejects.toThrow(/message changed/);
    expect(await app.call("receipts.list", {}, ws)).toEqual([]);
    expect(mailbox.sent).toHaveLength(0);

    await button("Send email with Cc").click();
    const check = button("Check Sent");
    await expect(check).toBeEnabled();
    expect(mailbox.sent).toHaveLength(1);
    expect(mailbox.sent[0]).toMatchObject({ from, to: [to, cc] });
    const raw = mailbox.sent[0]!.data;
    const split = raw.indexOf("\r\n\r\n");
    expect(split).toBeGreaterThan(0);
    const headers = raw
      .slice(0, split)
      .replace(/\r\n[ \t]+/g, " ")
      .split("\r\n");
    expect(headers).toEqual(
      expect.arrayContaining([
        "From: <" + from + ">",
        "To: <" + to + ">",
        "Cc: <" + cc + ">",
        "Subject: " + subject,
        "Message-ID: <" + draft.id + "@example.invalid>",
        "In-Reply-To: " + revised.id,
        "References: " + quote.id + " <billing@shop.invalid> " + revised.id,
        "Content-Transfer-Encoding: base64",
      ]),
    );
    expect(raw).not.toMatch(
      /^(Bcc|Auto-Submitted|Content-Disposition):|early@|omitted@|elsewhere@|private@|multipart\//im,
    );
    expect(Buffer.from(raw.slice(split + 4), "base64").toString("utf8")).toBe(text);

    await expect(app.call("inbox.send", request, ws)).rejects.toThrow(/whether this message was sent/);
    await check.click();
    await expect(page.getByText(/Some mailboxes save copies late/)).toBeVisible();
    expect(mailbox.sent).toHaveLength(1);
    await page.reload();
    mailbox.state.visibleInSent = true;
    await check.click();
    await expect(check).toHaveCount(0);
    const delivered = (await read()).messages.filter((m) => m.direction === "out");
    expect(delivered).toMatchObject([
      { id: draft.id, text, delivery: "sent", receipt_id: expect.any(String) },
    ]);
    expect(await app.call("receipts.list", {}, ws)).toMatchObject([
      { id: delivered[0]!.receipt_id, state: "confirmed", attempts: 1 },
    ]);
    expect(mailbox.reads.slice(-3)).toEqual(["Sent:search", "Sent:search", "Sent:header"]);
    expect(mailbox.sent).toHaveLength(1);
    expect(mailbox.unexpected).toEqual([]);
    expect(outside).toEqual([]);
  } finally {
    await mailbox.stop();
  }
});

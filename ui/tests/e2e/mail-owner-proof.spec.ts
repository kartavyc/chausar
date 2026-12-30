import { test, expect } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

test("recover from an empty lookup using provider settings without submitting", async ({ app, page }) => {
  const ws = await app.workspace("Manual mailbox");
  await app.call("connections.start", { connector: "mail" }, ws);
  const requests: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { id, op } = JSON.parse(String(message));
      if (op === "connections.mail_autoconfig" || op === "connections.finish") {
        requests.push(op);
        socket.send(JSON.stringify({ id, ok: null }));
      } else host.send(message);
    });
    host.onMessage((message) => socket.send(message));
  });
  await app.open(page, "/connections?panel=connector:mail", ws);
  await page.getByRole("button", { name: "Continue setup" }).click();
  const address = page.getByRole("textbox", { name: "Email address", exact: true });
  await address.fill("orders@shop.example");
  await page.getByRole("button", { name: "Find mail servers" }).press("Enter");
  await expect(page.getByText(/Could not find secure settings/)).toBeVisible();
  const incoming = page.getByRole("textbox", { name: "IMAP server" });
  await incoming.evaluate((input) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", "desk.shop.example:143");
    input.dispatchEvent(new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }));
  });
  await expect(incoming).toHaveValue("desk.shop.example");
  await expect(page.locator('[name="imap_port"]')).toHaveValue("143");
  await page.getByRole("button", { name: "Use the same server for SMTP" }).press("Enter");
  await expect(page.getByRole("textbox", { name: "SMTP server" })).toHaveValue("desk.shop.example");
  await page.getByText("Where do I find these settings?").press("Enter");
  await page.getByRole("button", { name: "Use SMTP port 587" }).press("Enter");
  await expect(page.locator('[name="smtp_port"]')).toHaveValue("587");
  await address.fill("orders@fastmail.com");
  await incoming.fill("custom.example");
  await page.getByRole("button", { name: /Use suggested servers/ }).press("Enter");
  await expect(incoming).toHaveValue("imap.fastmail.com");
  await page.getByRole("button", { name: "Undo suggested settings" }).press("Enter");
  await expect(incoming).toHaveValue("custom.example");
  await expect(page.getByText(/A server is outside fastmail.com/)).toBeVisible();
  expect(requests).toEqual(["connections.mail_autoconfig"]);
});

test("review and search a synthetic invoice without downloading or following links", async ({
  app,
  page,
}) => {
  test.setTimeout(45000);
  const ws = await app.workspace("Invoice viewer");
  const box = await organizationMailbox("bookkeeper@example.invalid");
  try {
    const connection = await box.connect(app, ws);
    box.receive("December order", undefined, Buffer.from("stand-in").toString("base64"));
    const { thread, message } = await filedEmail(app, ws, connection, "December order");
    const part = { name: "order.csv", section: "2", reference: "invoice", available: true };
    const data =
      "order,amount\n" +
      "item,5\n".repeat(24) +
      '"Shah, Co.",0008\n<img src=https://tracker.invalid/>,=SUM(1)';
    const reads: unknown[] = [];
    const outside: string[] = [];
    await page.route("https://tracker.invalid/**", (route) => {
      outside.push(route.request().url());
      return route.abort();
    });
    // Only the two attachment operations are synthetic. The mailbox and thread are local fixtures.
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((message) => {
        const { id, op, input } = JSON.parse(String(message));
        if (op === "inbox.mail_attachments") socket.send(JSON.stringify({ id, ok: [part] }));
        else if (op === "inbox.download_mail_attachment") {
          reads.push(input);
          socket.send(JSON.stringify({ id, ok: { ...part, base64: Buffer.from(data).toString("base64") } }));
        } else host.send(message);
      });
      host.onMessage((message) => socket.send(message));
    });
    await app.open(page, "/inbox?t=" + thread.id, ws);
    await page.getByRole("button", { name: "Look up downloadable attachments" }).press("Enter");
    const preview = page.getByRole("button", { name: "Preview order.csv, MIME part 2" });
    await expect(preview).toBeVisible();
    expect(reads).toEqual([]);
    await preview.press("Enter");
    const dialog = page.getByRole("dialog", { name: "order.csv" });
    await expect(dialog.getByText(/sender is unverified/)).toBeVisible();
    await expect(dialog.getByText("Rows 1 to 25 of 27")).toBeVisible();
    await dialog.getByRole("button", { name: "Next" }).press("Enter");
    await expect(dialog.getByText("=SUM(1)")).toBeVisible();
    await expect(dialog.locator("img, a, iframe, object, script")).toHaveCount(0);
    await dialog.getByRole("checkbox", { name: "Keep the first row as headings" }).press("Space");
    await dialog.getByRole("searchbox").fill("shah");
    await expect(dialog.getByRole("columnheader", { name: "amount" })).toBeVisible();
    await expect(dialog.getByRole("rowheader")).toHaveText("26");
    await expect(dialog.getByText("0008")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    expect(reads).toEqual([
      { message_id: message.id, thread_id: thread.id, section: "2", reference: "invoice" },
    ]);
    expect(outside).toEqual([]);
  } finally {
    await box.stop();
  }
});

import { createServer } from "node:http";
import { expect, test } from "./fixtures";
import { listenLocal } from "./loopback";

// Only a fictional number, a one-pixel placeholder and a local WAHA stand-in.
test("the owner cancels, links, chooses a direct chat, and unlinks", async ({ app, page }) => {
  const key = "fictional-local-key";
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
  const created: string[] = [];
  const deleted: string[] = [];
  const incomingOnly: boolean[] = [];
  const sentTexts: unknown[] = [];
  let status = "SCAN_QR_CODE";
  let timestamp = 0;
  const bridge = createServer(async (req, res) => {
    const url = new URL(req.url!, "http://127.0.0.1");
    const json = (val: unknown) =>
      res.writeHead(200, { "Content-Type": "application/json" }).end(JSON.stringify(val));
    if (req.headers["x-api-key"] !== key) return res.writeHead(401).end();
    if (req.method === "POST" && url.pathname === "/api/sessions") {
      let body = "";
      for await (const piece of req) body += piece;
      const session = JSON.parse(body);
      created.push(session.name);
      return json({ name: session.name, status: "STARTING" });
    }
    const name = created.at(-1);
    if (req.method === "POST" && url.pathname === "/api/sendText") {
      let body = "";
      for await (const piece of req) body += piece;
      const input = JSON.parse(body);
      sentTexts.push(input);
      return json({
        id: "true_12025550102@c.us_fictional",
        from: "12025550101@c.us",
        to: "12025550102@c.us",
        fromMe: true,
        hasMedia: false,
        body: input.text,
      });
    }
    if (url.pathname === `/api/sessions/${name}`) {
      if (req.method === "DELETE" && name) {
        deleted.push(name);
        return res.writeHead(204).end();
      }
      return json({
        name,
        engine: { engine: "GOWS" },
        config: { ignore: { groups: true } },
        status,
        me: status === "WORKING" ? { id: "12025550101@c.us" } : null,
      });
    }
    if (url.pathname === `/api/${name}/auth/qr`) return json({ mimetype: "image/png", data: png });
    if (
      status === "WORKING" &&
      [`/api/${name}/chats/all/messages`, `/api/${name}/chats/12025550102@c.us/messages`].includes(
        decodeURIComponent(url.pathname),
      )
    ) {
      incomingOnly.push(url.searchParams.get("filter.fromMe") === "false");
      // Return both even if the caller asked for incoming messages only.
      return json([
        {
          id: "fictional-sent",
          from: "12025550101@c.us",
          to: "12025550102@c.us",
          fromMe: true,
          hasMedia: false,
          timestamp: timestamp - 1,
          body: "Which order?",
        },
        {
          id: "fictional-message",
          from: "12025550102@c.us",
          fromMe: false,
          hasMedia: false,
          timestamp,
          body: "Are the paper lanterns ready?",
        },
      ]);
    }
    return res.writeHead(404).end();
  });
  const port = await listenLocal(bridge, 0);
  try {
    const ws = await app.workspace("Fictional lantern shop");
    const path = "/connections?panel=connector:whatsapp_device";
    await app.open(page, path, ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const show = async () => {
      await button("Link a device").click();
      await page.locator('input[name="port"]').fill(String(port));
      await page.locator('input[name="api_key"]').fill(key);
      await button("Show QR code").click();
      const code = page.getByRole("img", { name: "WhatsApp pairing QR code" });
      await expect(code).toBeVisible();
      await expect(code).toHaveJSProperty("naturalWidth", 1);
      await expect(page.getByText("Linked to +12025550101")).toHaveCount(0);
    };
    await show();
    await button("Cancel setup").click();
    await expect.poll(() => deleted.length).toBe(1);
    await show();
    status = "FAILED";
    await expect(page.getByText("The QR code expired. Start again to get a new code.")).toBeVisible({
      timeout: 15000,
    });
    await expect(page.getByRole("img", { name: "WhatsApp pairing QR code" })).toHaveCount(0);
    await page.keyboard.press("Escape");
    await button("Unlink").click();
    await expect.poll(() => deleted.length).toBe(2);
    status = "SCAN_QR_CODE";
    await show();
    expect(new Set(created).size).toBe(3);
    status = "WORKING";
    await expect(page.getByText("Linked to +12025550101")).toBeVisible({ timeout: 15000 });
    await button("Done").click();
    // WAHA's timestamps have only second precision. Ignore the partial second of linking.
    const afterLink = Math.floor(Date.now() / 1000);
    await expect.poll(() => Math.floor(Date.now() / 1000)).toBeGreaterThan(afterLink + 1);
    timestamp = Math.floor(Date.now() / 1000);
    await button("Choose a direct chat").click();
    await page.getByRole("combobox", { name: "Direct chat" }).click();
    await page.getByRole("option", { name: /12025550102/ }).click();
    const sent = page.getByRole("checkbox", { name: /Also include texts sent.*12025550102/ });
    await expect(sent).not.toBeChecked();
    await expect(app.call("inbox.threads", {}, ws)).resolves.toEqual([]);
    await button("Add to Inbox").click();
    await expect(page.getByText("Added one new message.")).toBeVisible();
    expect(incomingOnly).toEqual([true, true]);
    await sent.check();
    await button("Add to Inbox").click();
    await expect.poll(() => incomingOnly).toEqual([true, true, false]);
    await expect(sent).not.toBeChecked();
    await button("Open Inbox").click();
    await expect(page.getByText("Are the paper lanterns ready?").first()).toBeVisible();
    await expect(page.getByText("WhatsApp linked device", { exact: true })).toBeVisible();
    await button("+12025550102").click();
    await expect(page.getByText("Sent from the linked account", { exact: true })).toBeVisible();
    await expect(page.locator("blockquote")).toContainText("Which order?");
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    await reply.fill("They are ready.");
    await button("Review WhatsApp reply").click();
    const review = page.getByRole("region", { name: "Review WhatsApp reply" });
    await expect(review).toContainText("+12025550101");
    await expect(review).toContainText("+12025550102");
    await expect(review).toContainText("They are ready.");
    await button("Edit reply").click();
    await reply.fill("They are ready for collection.");
    await expect(button("Send this WhatsApp reply")).toHaveCount(0);
    await button("Review WhatsApp reply").click();
    await expect(review).toContainText("They are ready for collection.");
    expect(sentTexts).toEqual([]);
    await button("Send this WhatsApp reply").click();
    await expect(button("View receipt")).toBeVisible();
    expect(sentTexts).toEqual([
      {
        session: created.at(-1),
        chatId: "12025550102@c.us",
        text: "They are ready for collection.",
        linkPreview: false,
      },
    ]);
    await page.goto(app.url + path);
    await button("Unlink").click();
    await expect.poll(() => deleted).toEqual(created);
    await expect(button("Link a device")).toBeVisible();
    await expect(app.call("inbox.threads", { channel: "whatsapp_device" }, ws)).resolves.toHaveLength(1);
  } finally {
    bridge.closeAllConnections();
    bridge.close();
  }
});

import { test, expect } from "./fixtures";

test("custom mailbox lookup shares only the domain, discards late results and requires review", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Mail lookup");
  const row = (await app.call("connections.start", { connector: "mail" }, ws)) as { connection_id: string };
  const calls: { input: unknown; reply: (result: unknown) => void }[] = [];
  let submitted = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { id, op, input } = JSON.parse(String(message));
      if (op === "connections.mail_autoconfig") {
        calls.push({ input, reply: (ok) => socket.send(JSON.stringify({ id, ok })) });
      } else if (op === "connections.finish") {
        submitted = true;
      } else host.send(message);
    });
    host.onMessage((message) => socket.send(message));
  });
  await app.open(page, "/connections?panel=connector:mail", ws);
  await page.getByRole("button", { name: "Continue setup" }).click();
  const email = page.getByRole("textbox", { name: "Email address", exact: true });
  const incoming = page.getByRole("textbox", { name: "IMAP server" });
  const outgoing = page.getByRole("textbox", { name: "SMTP server" });
  const password = page.locator('input[name="password"]');
  const find = page.getByRole("button", { name: "Find mail servers" });
  const use = page.getByRole("button", { name: "Use these servers" });
  const servers = {
    source: "autoconfig.shop.example",
    imap_host: "imap.shop.example",
    imap_port: 993,
    smtp_host: "smtp." + "service".repeat(8) + ".example",
    smtp_port: 587,
  };
  await email.fill("store@shop.example");
  await incoming.fill("manual.shop.example");
  await password.fill("fictional");
  await expect(find).toBeVisible();
  expect(calls).toHaveLength(0);
  await find.press("Enter");
  await expect.poll(() => calls.length).toBe(1);
  expect(calls[0]!.input).toEqual({
    connection_id: row.connection_id,
    domain: "shop.example",
    review: expect.any(String),
  });
  await email.fill("sales@shop.example");
  calls[0]!.reply(servers);
  await expect(password).toHaveValue("");
  await find.click();
  await expect.poll(() => calls.length).toBe(2);
  calls[1]!.reply(null);
  await expect(page.getByText(/Could not find secure settings/)).toBeVisible();
  await expect(incoming).toHaveValue("manual.shop.example");
  await expect(use).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 780 });
  await password.fill("fictional");
  await find.click();
  await expect.poll(() => calls.length).toBe(3);
  calls[2]!.reply(servers);
  await expect(page.getByText(/A server is outside shop.example/)).toBeVisible();
  await expect(page.getByText(/587 · STARTTLS/)).toBeVisible();
  await expect(incoming).toHaveValue("manual.shop.example");
  await expect(outgoing).toHaveValue("");
  expect(
    await use.evaluate((button) => {
      const form = button.closest("form")!;
      return form.scrollWidth <= form.clientWidth + 1;
    }),
  ).toBe(true);
  await use.click();
  await expect(incoming).toHaveValue(servers.imap_host);
  await expect(outgoing).toHaveValue(servers.smtp_host);
  await expect(password).toHaveValue("");
  await expect(page.locator('input[name="smtp_port"]')).toHaveValue("587");
  await outgoing.fill("manual.shop.example");
  await expect(outgoing).toHaveValue("manual.shop.example");
  expect(submitted).toBe(false);
});

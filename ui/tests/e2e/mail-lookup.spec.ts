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
  await expect(page.getByText(/Mozilla and Google Public DNS/)).toBeVisible();
  await find.press("Enter");
  await expect.poll(() => calls.length).toBe(1);
  expect(calls[0]!.input).toEqual({
    connection_id: row.connection_id,
    domain: "shop.example",
    review: expect.any(String),
  });
  await email.fill("sales@shop.example");
  calls[0]!.reply({ ...servers, source: "srv:shop.example" });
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
  calls[2]!.reply({ ...servers, source: "mx:provider.example" });
  await expect(page.getByText(/This service may only filter mail/)).toBeVisible();
  await page.getByRole("button", { name: "Keep my settings" }).press("Enter");
  await expect(incoming).toHaveValue("manual.shop.example");
  await expect(password).toHaveValue("fictional");
  await expect(use).toHaveCount(0);
  await find.click();
  await expect.poll(() => calls.length).toBe(4);
  calls[3]!.reply({ ...servers, source: "srv:shop.example" });
  await expect(page.getByText(/public mail records for shop.example/)).toBeVisible();
  await expect(page.getByText(/A server is outside shop.example/)).toBeVisible();
  await expect(page.getByText(/SMTP server .*587 · STARTTLS/)).toBeVisible();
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
  await page.getByRole("button", { name: "Undo suggested settings" }).click();
  await expect(incoming).toHaveValue("manual.shop.example");
  await expect(outgoing).toHaveValue("");
  await expect(page.locator('input[name="smtp_port"]')).toHaveValue("465");
  await outgoing.fill("manual.shop.example");
  await expect(outgoing).toHaveValue("manual.shop.example");
  expect(submitted).toBe(false);
});

test("Hindi lookup preserves manual settings on an unusable answer and explains a stale mailbox", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Manual mail");
  await app.call("connections.start", { connector: "mail" }, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const requests: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { id, op } = JSON.parse(String(message));
      if (op === "connections.mail_autoconfig") {
        requests.push(op);
        const response =
          requests.length === 1
            ? {
                ok: {
                  source: "srv:shop.example",
                  imap_host: "mail.other.example",
                  imap_port: 993,
                  smtp_host: "relay.other.example",
                  smtp_port: 25,
                },
              }
            : { error: { code: "conflict", message: "stale" } };
        socket.send(JSON.stringify({ id, ...response }));
      } else if (op === "connections.finish") requests.push(op);
      else host.send(message);
    });
    host.onMessage((message) => socket.send(message));
  });
  await app.open(page, "/connections?panel=connector:mail", ws);
  await page.getByRole("button", { name: "सेटअप जारी रखें" }).click();
  await page.locator('input[name="address"]').fill("sales@shop.example");
  const manual = {
    imap_host: "read.shop.example",
    imap_port: "143",
    smtp_host: "write.shop.example",
    smtp_port: "587",
    username: "sales",
  };
  for (const [key, value] of Object.entries(manual)) await page.locator(`input[name="${key}"]`).fill(value);
  const find = page.getByRole("button", { name: "मेल सर्वर खोजें" });
  await find.click();
  await expect(page.getByText(/आपके भरे हुए विवरण नहीं बदले हैं/)).toBeVisible();
  await expect(page.getByRole("button", { name: "ये सर्वर भरें" })).toHaveCount(0);
  await find.click();
  await expect(page.getByText(/कनेक्शन बदल गया। यह विंडो बंद करें/)).toBeVisible();
  for (const [key, value] of Object.entries(manual))
    await expect(page.locator(`input[name="${key}"]`)).toHaveValue(value);
  expect(requests).toEqual(["connections.mail_autoconfig", "connections.mail_autoconfig"]);
});

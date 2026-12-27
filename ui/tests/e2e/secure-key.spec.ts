import { test, expect } from "./fixtures";

// Use only a fake Mac bridge. No real manager, keyboard/clipboard access or remote calls.
test("the secure Mac field sends only selected identifiers and confirms connection with the host", async ({
  app,
  page,
}, info) => {
  const workspace = await app.workspace("Research team");
  const { connection_id } = (await app.call("connections.start", { connector: "exa" }, workspace)) as {
    connection_id: string;
  };
  const calls: unknown[] = [];
  let done = false;
  await page.exposeFunction("fakeNative", (args: unknown) => {
    calls.push(args);
    return (done = calls.length === 2);
  });
  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          core: {
            invoke: async (name: string, args: unknown) => {
              if (name === "enter_connection_key")
                return (window as unknown as { fakeNative: (a: unknown) => Promise<boolean> }).fakeNative(
                  args,
                );
              if (name === "device_palettes") return { palettes: [], skipped: 0, limited: false };
              return false;
            },
          },
        },
      });
    },
    { url: app.url, token: app.token },
  );
  let sent = 0;
  const row = (await app.call("connections.get", { id: connection_id }, workspace)) as object;
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const { op, id } = JSON.parse(String(msg));
      if (op === "connections.finish" || op === "connections.native_key") {
        sent++;
        return socket.send(JSON.stringify({ id, error: { code: "denied", message: "unexpected" } }));
      }
      if (done && op === "connections.get")
        return socket.send(
          JSON.stringify({ id, ok: { ...row, account: { id: "exa", name: "Exa account" }, state: "ready" } }),
        );
      host.send(msg);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=connector:exa", workspace);
  await page.getByRole("button", { name: "Continue setup" }).click();
  const dialog = page.getByRole("dialog", { name: "Connect Exa" });
  const secure = dialog.getByRole("button", { name: "Enter in a secure Mac field" });
  await expect(secure).toBeVisible();
  await expect(dialog.getByText(/api.exa.ai and Research team/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("mac-key.png") });
  expect(calls).toHaveLength(0);
  const input = dialog.locator('input[type="password"]');
  await input.fill("synthetic-ignored");
  await secure.click();
  await expect(input).toHaveValue("");
  await expect(secure).toBeEnabled();
  expect(calls).toEqual([{ server: app.url, workspace, connection: connection_id, connector: "exa" }]);
  await secure.click();
  await expect(dialog.getByText(/Connected as Exa account/)).toBeVisible();
  expect(sent).toBe(0);
  expect(calls).toHaveLength(2);
});

test("ordinary forms clear typed secrets before a result and never echo provider text", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Independent research");
  await app.call("connections.start", { connector: "exa" }, ws);
  const key = "do-not-retain-123";
  let sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const { op, id, input } = JSON.parse(String(msg));
      if (op === "connections.finish") {
        if (input.values.key === key) sends++;
        return socket.send(
          JSON.stringify({ id, error: { code: "auth_required", message: "Rejected " + key } }),
        );
      }
      host.send(msg);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=connector:exa", ws);
  await page.getByRole("button", { name: "Continue setup" }).click();
  const dialog = page.getByRole("dialog", { name: "Connect Exa" });
  await expect(dialog.getByRole("button", { name: "Enter in a secure Mac field" })).toHaveCount(0);
  const field = dialog.locator("input[type=password]");
  await field.fill(key);
  await dialog.getByRole("button", { name: "Connect", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText("Check the sign-in details");
  expect(sends).toBe(1);
  await expect(field).toHaveValue("");
  await expect(page.locator("body")).not.toContainText(key);
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(key);
});

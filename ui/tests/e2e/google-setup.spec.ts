import { test, expect } from "./fixtures";
import type { Connection, ConnectStep } from "../../src/contracts";

test("Google setup has a browser button and no credential form by default", async ({ app, page }, info) => {
  const ws = await app.workspace("Book club");
  for (const [id, name] of [
    ["gmail", "Gmail"],
    ["gcal", "Google Calendar"],
    ["sheets", "Google Sheets"],
  ]) {
    await app.open(page, "/connections?panel=connector:" + id, ws);
    await expect(page.getByRole("button", { name: "Connect " + name, exact: true })).toBeEnabled();
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(page.getByText("Google client ID")).toHaveCount(0);
    if (id === "gmail") await page.screenshot({ path: info.outputPath("gmail.png") });
  }
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("an unfinished Gmail setup can resume or cancel without a duplicate or an early check", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Lessons");
  const pending = (await app.call("connections.start", { connector: "gmail" }, ws)) as ConnectStep;
  await app.open(page, "/connections", ws);
  await expect(page.getByText("Finish setup", { exact: true })).toBeVisible();
  await expect(page.getByText("Connected", { exact: true })).toHaveCount(0);
  await app.open(page, "/connections?panel=connector:gmail", ws);
  await expect(page.getByRole("button", { name: "Check", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Connect another account" })).toHaveCount(0);
  await page.getByRole("button", { name: "Continue setup" }).click();
  const dialog = page.getByRole("dialog", { name: "Connect Gmail" });

  const file = dialog.locator("input[type=file]");
  await file.setInputFiles({
    name: "web.json",
    mimeType: "application/json",
    buffer: Buffer.from('{"web":{}}'),
  });
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Continue to Google" })).toHaveCount(0);
  await file.setInputFiles({
    name: "desktop.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        installed: {
          client_id: "example.apps.googleusercontent.com",
          client_secret: "invented",
          auth_uri: "https://example.invalid",
        },
      }),
    ),
  });
  await expect(dialog.getByRole("button", { name: "Continue to Google" })).toBeVisible();
  await expect(dialog).not.toContainText("invented");
  await page.evaluate(() => {
    window.open = (url) => {
      document.title = new URL(String(url)).origin;
      return null;
    };
  });
  await dialog.getByRole("button", { name: "Continue to Google" }).click();
  await expect(dialog.getByText("Waiting for sign-in")).toBeVisible();
  await expect(page).toHaveTitle("https://accounts.google.com");
  await expect(dialog).not.toContainText("invented");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  const accounts = (await app.call("connections.list", {}, ws)) as Connection[];
  expect(accounts.map((x) => x.id)).toEqual([pending.connection_id]);
  await page.getByRole("button", { name: "Cancel setup" }).click();
  await expect(page.getByRole("button", { name: "Cancel setup" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Connect Gmail", exact: true })).toBeVisible();
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
});

test("an existing disabled Composio account stays off and is never silently replaced", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Existing tools");
  const { id } = (await app.call(
    "mcp.add",
    { name: "Composio Connect", transport: { kind: "http", url: "https://connect.composio.dev/mcp" } },
    ws,
  )) as { id: string };
  await app.call("mcp.set_enabled", { id, enabled: false }, ws);
  await app.open(page, "/connections?panel=connector:gmail", ws);
  await page.getByRole("button", { name: "Review Composio Connect settings" }).click();
  await expect(page).toHaveURL(/panel=mcp(:|%3A)/);
  expect(await app.call("mcp.list", {}, ws)).toMatchObject([{ id, enabled: false }]);
});

test("browser sign-in rejects the wrong site, then reuses one server and waits for consent", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Remote accounts");
  let requests = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg)) as { op: string; id: number };
      if (f.op === "mcp.sign_in") {
        requests++;
        const open_url =
          requests === 1
            ? "https://example.invalid/oauth/authorize"
            : "https://connect.composio.dev/oauth/authorize";
        return socket.send(JSON.stringify({ id: f.id, ok: { open_url } }));
      }
      server.send(msg);
    });
    server.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=connector:gmail", ws);
  await page.evaluate(() => {
    window.open = (url) => {
      document.title = new URL(String(url)).origin;
      return null;
    };
  });
  const dialog = page.getByRole("complementary", { name: "Details" });
  const begin = dialog.getByRole("button", { name: "Connect Gmail" });
  await begin.click();
  await expect(dialog.getByRole("alert")).toBeVisible();
  await expect(page).not.toHaveTitle("https://example.invalid");
  await begin.click();
  await expect(page).toHaveTitle("https://connect.composio.dev");
  await expect(dialog.getByText("Finish in your browser")).toBeVisible();
  expect(requests).toBe(2);
  expect(await app.call("mcp.list", {}, ws)).toMatchObject([
    { signed_in: false, transport: { url: "https://connect.composio.dev/mcp" } },
  ]);
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
});

test("the first click opens the provider in a tab and a key page does not create an account", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Production studio");
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg)) as { op: string; id: number };
      if (f.op === "mcp.sign_in")
        return socket.send(
          JSON.stringify({
            id: f.id,
            ok: { open_url: "https://higgsfield.ai/_clerk/oauth/authorize?state=example" },
          }),
        );
      server.send(msg);
    });
    server.onMessage((msg) => socket.send(msg));
  });
  await page
    .context()
    .route(/^https:\/\/(higgsfield.ai|platform.openai.com)\//, (route) =>
      route.fulfill({ body: "Local sign-in test" }),
    );
  for (const [id, label, url] of [
    ["higgsfield", "Connect Higgsfield", "https://higgsfield.ai/_clerk/oauth/authorize?state=example"],
    ["openai", "Open OpenAI", "https://platform.openai.com/api-keys"],
  ] as const) {
    await app.open(page, "/connections?panel=connector:" + id, ws);
    const tab = page.context().waitForEvent("page");
    await page.getByRole("button", { name: label, exact: true }).click();
    const opened = await tab;
    await expect(opened).toHaveURL(url);
    await opened.close();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  }
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
});

test("signed-in Composio is distinct from Gmail and checking again updates the answer", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Account status");
  const server = (await app.call(
    "mcp.add",
    { name: "Composio Connect", transport: { kind: "http", url: "https://connect.composio.dev/mcp" } },
    ws,
  )) as { id: string };
  let checks = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const target = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg)) as { op: string; id: number; input: { app: string; id: string } };
      if (f.op === "mcp.list")
        return socket.send(
          JSON.stringify({ id: f.id, ok: [{ ...server, state: "ready", signed_in: true }] }),
        );
      if (f.op === "mcp.app_linked") {
        checks++;
        return socket.send(
          JSON.stringify({ id: f.id, ok: checks > 1 && f.input.app === "gmail" && f.input.id === server.id }),
        );
      }
      target.send(msg);
    });
    target.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections?panel=connector:gmail", ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByText("Signed in to Composio", { exact: true })).toBeVisible();
  const verify = panel.getByRole("button", { name: "Check Gmail access" });
  expect(checks).toBe(0);
  await verify.click();
  await expect(panel.getByText("Gmail is not linked yet")).toBeVisible();
  await page.screenshot({ path: info.outputPath("check-gmail.png") });
  await verify.click();
  await expect(panel.getByText("Gmail is linked through Composio")).toBeVisible();
  expect(checks).toBe(2);
  await app.open(page, "/connections?panel=connector:gcal", ws);
  await expect(page.getByRole("button", { name: "Check Google Calendar access" })).toBeVisible();
  await expect(page.getByText("Gmail is linked through Composio")).toHaveCount(0);
  expect(checks).toBe(2);
});

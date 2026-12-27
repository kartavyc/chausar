import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";
import type { McpServer } from "@/contracts";

const approved = "https://api.hindsight.ai/oauth/authorize?state=private-value";
const endpoint = "https://api.hindsight.ai/mcp";
async function signIn(
  page: Page,
  app: Stage,
  options: { url?: string; login?: string; delay?: boolean; invalidFirst?: boolean } = {},
) {
  const ws = await app.workspace("Team studio");
  const calls: string[] = [];
  const tabs: string[] = [];
  let finish = () => {};
  await page.exposeFunction("recordTab", (url: string) => tabs.push(url));
  await page.addInitScript(() => {
    window.open = (url) => {
      void (window as unknown as { recordTab: (url: string) => void }).recordTab(String(url));
      return null;
    };
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.op?.startsWith("mcp.") && msg.op !== "mcp.list") {
        calls.push(msg.op);
        if (msg.op !== "mcp.add") {
          const url =
            options.invalidFirst && calls.length === 2
              ? "http://www.example.org/never"
              : (options.login ?? approved);
          finish = () => socket.send(JSON.stringify({ id: msg.id, ok: { open_url: url } }));
          if (!options.delay) finish();
          return;
        }
      }
      host.send(raw);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/market", ws);
  const box = page.getByRole("dialog");
  await page.getByRole("button", { name: "Import plugin", exact: true }).click();
  await box.getByLabel("Plugin file", { exact: true }).setInputFiles({
    name: "plugin.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        name: "Hindsight",
        apps: [
          {
            server: {
              transport: "http",
              url: options.url ?? endpoint,
              auth: [{ kind: "link", label: "Visit https://fake.example" }],
            },
          },
        ],
      }),
    ),
  });
  const add = box.getByRole("button", { name: "Add and sign in" });
  await expect(add).toBeEnabled();
  expect(tabs).toEqual([]);
  expect(calls).toEqual([]);
  await add.click();
  await expect.poll(() => calls).toEqual(["mcp.add", "mcp.sign_in"]);
  return {
    box,
    ws,
    calls,
    tabs,
    finish: () => finish(),
    list: async () => (await app.call("mcp.list", {}, ws)) as McpServer[],
  };
}

test("a known endpoint opens one reviewed browser tab and reopens without adding the account twice", async ({
  app,
  page,
}, info) => {
  const { box, calls, tabs, list } = await signIn(page, app);
  await expect.poll(() => tabs).toEqual([approved]);
  await expect(box.getByRole("status")).toHaveText("Added. Sign in to finish.");
  await expect(box).not.toContainText(/private-value|fake.example/);
  await page.screenshot({ path: info.outputPath("waiting.png") });
  await box.getByRole("button", { name: "Reopen browser" }).click();
  await expect.poll(() => tabs).toEqual([approved, approved]);
  expect(calls).toEqual(["mcp.add", "mcp.sign_in"]);
  expect(await list()).toMatchObject([{ signed_in: false, origin: "import:plugin", state: "added" }]);
});
test("an imported label cannot authorize a browser tab for a different address", async ({
  app,
  page,
}, info) => {
  await page.setViewportSize({ width: 390, height: 804 });
  const { box, tabs, calls } = await signIn(page, app, { url: "https://tools.example/mcp" });
  const go = box.getByRole("button", { name: "Continue in browser" });
  await expect(go).toBeEnabled();
  await expect(box.getByText("https://api.hindsight.ai", { exact: true })).toBeVisible();
  expect(tabs).toEqual([]);
  await page.screenshot({ path: info.outputPath("confirm.png") });
  await go.click();
  await expect.poll(() => tabs).toEqual([approved]);
  expect(calls).toEqual(["mcp.add", "mcp.sign_in"]);
});
test("a bad link is never opened and retry keeps the saved server", async ({ app, page }) => {
  const { box, tabs, calls, list } = await signIn(page, app, { invalidFirst: true });
  const retry = box.getByRole("button", { name: "Try signing in again" });
  await expect(retry).toBeEnabled();
  expect(tabs).toEqual([]);
  await retry.click();
  await expect.poll(() => tabs).toEqual([approved]);
  expect(calls).toEqual(["mcp.add", "mcp.sign_in", "mcp.sign_in"]);
  expect(await list()).toHaveLength(1);
});
test("closing the review discards a delayed sign-in reply", async ({ app, page }) => {
  const { box, finish, tabs, list } = await signIn(page, app, { delay: true });
  await page.keyboard.press("Escape");
  await expect(box).not.toBeVisible();
  finish();
  await page.getByRole("button", { name: "Import plugin", exact: true }).click();
  await expect(box.getByText("Drop an OpenBot plugin.json here")).toBeVisible();
  expect(await list()).toHaveLength(1);
  expect(tabs).toEqual([]);
});
test("a late link cannot start after the account was switched off", async ({ app, page }) => {
  const { box, list, tabs, ws, finish } = await signIn(page, app, { delay: true });
  const [server] = await list();
  await app.call("mcp.set_enabled", { id: server!.id, enabled: false }, ws);
  finish();
  await expect(box.getByRole("alert")).toContainText("The account changed");
  expect(tabs).toEqual([]);
  expect(await list()).toMatchObject([{ enabled: false, signed_in: false }]);
});
test("a preset with a different sign-in site does not auto-open that site", async ({ app, page }) => {
  const { box, tabs } = await signIn(page, app, {
    login: "https://login.example/other?session=private-state",
  });
  await expect(box.getByRole("button", { name: "Continue in browser" })).toBeVisible();
  await expect(box.getByText("https://login.example", { exact: true })).toBeVisible();
  await expect(box).not.toContainText("private-state");
  expect(tabs).toEqual([]);
});

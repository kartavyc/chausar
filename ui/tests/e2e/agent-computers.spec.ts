import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { test, expect, KEYS, type Stage } from "./fixtures";

async function computers(page: Page, local: Stage, remote: Stage, role: "member" | "viewer") {
  const here = await local.workspace("Design room");
  await remote.call("providers.connect", { id: "openai", key: KEYS.good });
  const there = await remote.workspace("Design room");
  const hidden = await remote.workspace("Other work");
  const settings = { name: "Studio", role: "Reviews work", instructions: "Review the brief." };
  const remoteAgent = (await remote.call("agents.create", settings, there)) as { id: string };
  await remote.call("agents.create", { ...settings, name: "Private assistant" }, hidden);
  await local.call("agents.create", settings, here);
  const { code } = (await remote.call("devices.pair_start", { name: "Desk", role, workspaces: [there] })) as {
    code: string;
  };
  const response = await fetch(remote.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk" }),
  });
  const { ok } = await response.json();
  const host = new URL(remote.url).host;
  const root = new URL("../../../", import.meta.url).pathname;
  const ui = process.env.CHAUSAR_UI ?? join(root, "ui/dist");
  const config = JSON.parse(readFileSync(join(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8"));
  await page.route("http://tauri.localhost/**", async (route) => {
    const path = new URL(route.request().url()).pathname;
    await route.fulfill({
      path: join(ui, /\.\w+$/.test(path) ? path : "index.html"),
      headers: { "content-security-policy": config.app.security.csp },
    });
  });
  await page.context().grantPermissions(["local-network-access"], { origin: "http://tauri.localhost" });
  await page.addInitScript(
    ({ a, b, ws }) => {
      Object.assign(window, { __CHAUSAR__: a });
      if (!localStorage.getItem("chausar.servers"))
        localStorage.setItem("chausar.servers", JSON.stringify({ servers: [b], current: null }));
      sessionStorage.setItem("chausar.window-workspace." + new URL(a.url).host, ws);
    },
    {
      a: { url: local.url, token: local.token, platform: "desktop" },
      b: { id: host, name: "This computer", url: remote.url, token: ok.token },
      ws: here,
    },
  );
  return { host, here, there, remoteAgent };
}

test("a selected member starts exactly one new chat on the chosen computer without touching local work", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, here, there, remoteAgent } = await computers(page, app, fresh, "member");
  const requests: string[] = [];
  page.on("websocket", (s) => {
    if (new URL(s.url()).host === host) requests.push("opened");
  });
  await page.goto("http://tauri.localhost/chat/new");
  const draft = page.locator("textarea").last();
  await draft.fill("Keep this local");
  const header = page.getByRole("button", { name: /All computers/ });
  await header.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Agents on all computers" });
  const local = dialog.getByRole("region", { name: "This computer", exact: true });
  await expect(local.getByText("Studio", { exact: true })).toBeVisible();
  expect(requests).toEqual([]);
  const other = dialog.getByRole("region", { name: host, exact: true });
  await other.getByRole("button", { name: host, exact: true }).click();
  const start = other.getByRole("button", { name: "Start a chat with Studio" });
  await expect(start).toBeVisible();
  await expect(dialog).not.toContainText(/Other work|Private assistant|Keep this local/);
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(other.getByText(/No recent direct chat/)).toBeVisible();
  expect(await fresh.call("conversations.list", {}, there)).toEqual([]);
  await page.screenshot({ path: info.outputPath("computers.png") });
  await start.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("");
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  const chats = (await fresh.call("conversations.list", {}, there)) as { id: string; agent_ids: string[] }[];
  expect(chats).toHaveLength(1);
  expect(chats[0]?.agent_ids).toEqual([remoteAgent.id]);
  expect(new URL(page.url()).pathname).toBe("/chat/" + chats[0]!.id);
  expect(await fresh.call("messages.list", { conversation_id: chats[0]!.id }, there)).toEqual([]);
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("chausar.servers")!).current)).toBe(
    new URL(app.url).host,
  );
  await page.screenshot({ path: info.outputPath("remote.png") });
  await draft.fill("Only on that computer");
  await page.goBack();
  await expect(header).toContainText("This computer");
  await expect(draft).toHaveValue("Keep this local");
  await page.goForward();
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("Only on that computer");
  await page.goBack();
  await header.click();
  await other.getByRole("button", { name: host, exact: true }).click();
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(header).toContainText(host);
  await expect(draft).toHaveValue("Only on that computer");
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
  await header.click();
  await other.getByRole("button", { name: "Open latest chat with Studio" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(draft).toHaveValue("Only on that computer");
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
  await page.reload();
  await expect(page.getByRole("alert").filter({ hasText: "Check which computer" })).toBeVisible();
  await expect(page.locator("textarea")).toHaveCount(0);
  await page.goto("http://tauri.localhost/chat/new");
  await expect(draft).toHaveValue("Keep this local");
});

test("a read-only computer offers no start and revoked access removes names", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, there } = await computers(page, app, fresh, "viewer");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("http://tauri.localhost/agents");
  await page.getByRole("button", { name: /All computers/ }).click();
  const remote = page.getByRole("region", { name: host, exact: true });
  await remote.getByRole("button", { name: host, exact: true }).click();
  await expect(remote.getByText("Studio", { exact: true })).toBeVisible();
  await expect(remote.getByRole("button", { name: /Start a chat/ })).toHaveCount(0);
  await expect(remote).not.toContainText(/Private assistant|Other work/);
  await page.screenshot({ path: info.outputPath("narrow.png") });
  const devices = (await fresh.call("devices.list", {})) as { id: string; name: string }[];
  await fresh.call("devices.revoke", { id: devices.find((d) => d.name === "Desk")!.id });
  await expect(remote.getByText("Studio", { exact: true })).toHaveCount(0);
  await expect(remote.getByRole("alert")).toBeVisible({ timeout: 17000 });
  expect(await fresh.call("conversations.list", {}, there)).toEqual([]);
});

test("number keys switch saved computers in this window, preserve drafts and leave dialogs alone", async ({
  app,
  fresh,
  page,
}, info) => {
  const { host, there, here, remoteAgent } = await computers(page, app, fresh, "member");
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  const c = (await fresh.call("conversations.create", { agent_ids: [remoteAgent.id] }, there)) as {
    id: string;
  };
  await fresh.call(
    "messages.send",
    { conversation_id: c.id, text: "Read the fictional studio brief" },
    there,
  );
  await page.goto("http://tauri.localhost/chat/new");
  const box = page.locator("textarea[data-message]").last();
  const header = page.getByRole("button", { name: /All computers/ });
  await box.fill("Draft on the Mac");
  await header.click();
  const dialog = page.getByRole("dialog", { name: "Agents on all computers" });
  const remote = dialog.getByRole("region", { name: host, exact: true });
  await expect(remote.locator("kbd")).toContainText("2");
  await remote.getByRole("button", { name: host, exact: true }).click();
  await expect(remote.getByLabel(/\d+ unread/).first()).toBeVisible({ timeout: 15000 });
  await expect(dialog).not.toContainText(/Read the fictional|Private assistant|Draft on the Mac/);
  await remote
    .getByLabel(/\d+ unread/)
    .first()
    .scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("numbered.png") });
  await page.keyboard.press("Control+Meta+2");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await box.press("Meta+2");
  await expect(page).toHaveURL(/\/chat\/new$/);
  await box.press("Control+Meta+2");
  await expect(page).toHaveURL(/\/agents\?computer=/);
  await expect(header).toContainText(host);
  await expect(page.getByRole("link", { name: /Studio.*Reviews work/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "New agent", exact: true })).toHaveCount(0);
  await page.goBack();
  await expect(header).toContainText("This computer");
  await expect(box).toHaveValue("Draft on the Mac");
  await page.goForward();
  await expect(header).toContainText(host);
  await page.keyboard.press("Control+Meta+1");
  await expect(header).toContainText("This computer");
  await expect(page.getByRole("button", { name: "New agent", exact: true })).toBeVisible();
  await page.goBack();
  await expect(header).toContainText(host);
  // No persistent host selection, even on a copied number-key destination.
  await page.reload();
  await expect(page.getByRole("alert").filter({ hasText: "This computer link expired" })).toBeVisible();
  await page.getByRole("button", { name: "Open current team" }).click();
  await expect(header).toContainText("This computer");
  expect(await app.call("conversations.list", {}, here)).toEqual([]);
  expect(await fresh.call("conversations.list", {}, there)).toHaveLength(1);
});

test("a personal command keeps its shifted number instead of changing computer", async ({
  app,
  fresh,
  page,
}) => {
  const { host } = await computers(page, app, fresh, "member");
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
    localStorage.setItem("chausar.prefs", JSON.stringify({ shortcuts: { keys: "mod+@" } }));
  });
  await page.goto("http://tauri.localhost/chat/new");
  const header = page.getByRole("button", { name: /All computers/ });
  await expect(header).toContainText("This computer");
  await page.keyboard.press("Control+Shift+Digit2");
  const keys = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(keys).toBeVisible();
  await expect(keys).toContainText("Switch computer");
  await expect(keys).not.toContainText(host);
  await expect(page).toHaveURL(/\/chat\/new$/);
  await page.keyboard.press("Escape");
  await header.click();
  await page.getByRole("button", { name: "Switch to " + host }).click();
  await expect(header).toContainText(host);
  await page.keyboard.press("Control+Shift+Digit1");
  await expect(header).toContainText("This computer");
});

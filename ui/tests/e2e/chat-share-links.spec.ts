import { type Page, expect, test as base } from "@playwright/test";
import { DatabaseSync } from "node:sqlite";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Agent, Conversation, Workspace } from "../../src/contracts";
import { startEngine, type World } from "./engine";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

async function engine(give: (world: World) => Promise<void>) {
  const home = mkdtempSync(join(tmpdir(), "chausar-share-test-"));
  try {
    const world = await startEngine(0, { ui, env: { HOME: home, PATH: "/usr/bin:/bin" } });
    try {
      await give(world);
    } finally {
      await world.kill();
      world.stop();
    }
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
}

const test = base.extend<{ host: World; remote: World }>({
  // oxlint-disable-next-line no-empty-pattern
  host: async ({}, give) => engine(give),
  // oxlint-disable-next-line no-empty-pattern
  remote: async ({}, give) => engine(give),
});
test.describe.configure({ mode: "serial" });

const agentName = "Journal keeper";
const title = "Fictional launch notes";
const reply = "Keep the launch notes in the sample archive.";

async function setup(host: World) {
  const ws = (await host.call("workspaces.create", {
    name: "Sample project",
    kind: "business",
  })) as Workspace;
  const second = (await host.call("workspaces.create", {
    name: "Other project",
    kind: "business",
  })) as Workspace;
  const agent = (await host.call("agents.create", { name: agentName }, ws.id)) as Agent;
  const other = (await host.call("agents.create", { name: "Other assistant" }, ws.id)) as Agent;
  const chat = (await host.call(
    "conversations.create",
    { title, agent_ids: [agent.id] },
    ws.id,
  )) as Conversation;
  const db = new DatabaseSync(join(host.home, "chausar.sqlite"));
  try {
    const id = "msg_" + crypto.randomUUID().replaceAll("-", "");
    const now = Date.now();
    db.exec("PRAGMA busy_timeout=5000; BEGIN");
    db.prepare(
      "INSERT INTO messages(id,workspace_id,conversation_id,sender,agent_id,state,text,created_at,updated_at) VALUES(?,?,?,?,?,'complete',?,?,?)",
    ).run(id, ws.id, chat.id, "agent", agent.id, reply, now, now);
    db.prepare("INSERT INTO message_parts(message_id,idx,body) VALUES(?,0,?)").run(
      id,
      JSON.stringify({ type: "text", text: reply }),
    );
    db.prepare("UPDATE conversations SET last_at=? WHERE id=?").run(now, chat.id);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
  return { ws: ws.id, second: second.id, agent: agent.id, other: other.id, chat: chat.id };
}

function saved(host: World) {
  return { id: new URL(host.url).host, url: host.url, name: "Saved test computer", token: host.token };
}

async function ready(
  page: Page,
  host: World,
  workspace: string,
  desktop?: { other?: World; hindi?: boolean; origin?: string },
) {
  const own = saved(host);
  const origin = desktop?.origin ?? host.url;
  await page.addInitScript(
    ({ origin, own, other, workspace, desktop, hindi }) => {
      if (location.origin !== origin) return;
      if (desktop) {
        window.__CHAUSAR__ = { ...own, platform: "desktop" };
        window.__TAURI__ = {
          event: {
            listen: async (event, receive) => {
              const name = `test-native-${event}`;
              const deliver = (event: Event) => receive({ payload: (event as CustomEvent).detail });
              window.addEventListener(name, deliver);
              return () => window.removeEventListener(name, deliver);
            },
          },
        };
      }
      if (other)
        localStorage.setItem("chausar.servers", JSON.stringify({ current: own.id, servers: [own, other] }));
      localStorage.setItem(
        "chausar.prefs",
        JSON.stringify({ language: hindi ? "hi" : "en", lookedAround: [own.url] }),
      );
      const key = "chausar.window-workspace." + own.id;
      if (!sessionStorage.getItem(key)) sessionStorage.setItem(key, workspace);
    },
    {
      origin,
      own,
      other: desktop?.other && saved(desktop.other),
      workspace,
      desktop: !!desktop,
      hindi: desktop?.hindi,
    },
  );
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  await page.goto(desktop ? origin : `${host.url}/#token=${host.token}`);
}

async function copyChat(page: Page) {
  await page.getByRole("button", { name: "More for this conversation", exact: true }).click();
  await page.getByRole("menuitem", { name: "Copy chat link", exact: true }).click();
  await expect(page.getByText("Link copied", { exact: true })).toBeVisible();
  return new URL(await page.evaluate(() => navigator.clipboard.readText()));
}

test("copied web links open the exact agent and workspace, and an archived chat opens read-only", async ({
  host,
  page,
}) => {
  const { ws, second, agent, other, chat } = await setup(host);
  await ready(page, host, ws);
  await page.goto(`${host.url}/agents/${agent}`);
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Copy agent link", exact: true }).click();
  await expect(page.getByText("Link copied", { exact: true })).toBeVisible();
  const agentLink = new URL(await page.evaluate(() => navigator.clipboard.readText()));
  expect(agentLink.origin + agentLink.pathname).toBe(`${host.url}/agents/${agent}`);
  expect(agentLink.searchParams.get("workspace")).toBe(ws);
  expect(agentLink.href).not.toContain(host.token);
  const chooseOtherWorkspace = () =>
    page.evaluate(
      ([host, workspace]) => {
        sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      },
      [new URL(host.url).host, second] as const,
    );
  await chooseOtherWorkspace();
  await page.goto(agentLink.href);
  await expect(page.getByRole("heading", { name: agentName, exact: true })).toBeVisible();

  await page.goto(`${host.url}/chat/${chat}`);
  const link = await copyChat(page);
  expect(link.origin + link.pathname).toBe(`${host.url}/chat/${chat}`);
  expect(Object.fromEntries(link.searchParams)).toEqual({
    "chat-link": "1",
    server: host.url,
    workspace: ws,
    agent,
  });
  expect(link.hash).toBe("");
  expect(link.href).not.toContain(host.token);

  await host.call("conversations.archive", { id: chat }, ws);
  const calls: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((frame) => {
      const request = JSON.parse(frame.toString()) as { op?: string };
      if (request.op) calls.push(request.op);
      server.send(frame);
    });
  });
  await chooseOtherWorkspace();
  await page.goto(link.href);
  await expect(page.getByText("This conversation is archived.", { exact: true })).toBeVisible();
  await expect(page.getByRole("log").getByText(reply, { exact: true })).toBeVisible();
  await expect(page.getByRole("main").getByRole("textbox")).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Open it again", exact: true })).toHaveCount(0);
  expect(calls).not.toContain("conversations.restore");
  expect(calls).not.toContain("conversations.read");
  expect(await host.call("conversations.get", { id: chat }, ws)).toMatchObject({ state: "archived" });

  for (const [key, value] of [
    ["workspace", second],
    ["agent", other],
    ["server", "https://unknown.invalid"],
  ] as const) {
    const wrong = new URL(link);
    wrong.searchParams.set(key, value);
    await page.goto(wrong.href);
    await expect(page.getByRole("heading", { name: "This link is unavailable" })).toBeVisible();
    await expect(page.getByText(reply, { exact: true })).toHaveCount(0);
  }
});

test("desktop links wait for a saved computer and reconnect to the same chat in Hindi", async ({
  host,
  remote,
  page,
}) => {
  const { ws, chat } = await setup(remote);
  await ready(page, remote, ws, {});
  await page.goto(`${remote.url}/chat/${chat}`);
  const link = await copyChat(page);
  expect(link.protocol + "//" + link.host).toBe("chausar://open");
  expect(link.searchParams.get("server")).toBe(remote.url);
  expect(link.href).not.toContain(remote.token);
  await page.getByRole("button", { name: "More for this conversation", exact: true }).click();
  await page.getByRole("menuitem", { name: "Copy chat web link", exact: true }).click();
  await expect
    .poll(() => page.evaluate(() => navigator.clipboard.readText()))
    .toBe(remote.url + link.pathname + link.search);
  const origin = "http://tauri.localhost";
  await page.context().route(`${origin}/**`, (route) => {
    const path = new URL(route.request().url()).pathname;
    return route.fulfill({ path: join(ui, /\.\w+$/.test(path) ? path : "index.html") });
  });
  await page.context().grantPermissions(["local-network-access"], { origin });
  const local = (await host.call("workspaces.create", {
    name: "Local project",
    kind: "business",
  })) as Workspace;
  const localAgent = (await host.call("agents.create", { name: "Local assistant" }, local.id)) as Agent;
  await ready(page, host, local.id, { other: remote, hindi: true, origin });
  await page.goto(`${origin}/agents/${localAgent.id}`);
  await expect(page.getByRole("heading", { name: "Local assistant", exact: true })).toBeVisible();
  await remote.kill();
  // Hand the app the same path as the native chausar://open handler.
  await page.evaluate(
    (path) => window.dispatchEvent(new CustomEvent("test-native-navigate", { detail: path })),
    link.pathname + link.search,
  );
  await expect(page.getByRole("heading", { name: "दूसरे कंप्यूटर पर लिंक खोलें?" })).toBeVisible();
  await page.getByRole("button", { name: "Saved test computer पर खोलें", exact: true }).click();
  await expect(page.getByRole("heading", { name: "चौसर के जुड़ने पर यह लिंक खुलेगा" })).toBeVisible();
  await remote.restart();
  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  await expect(page.getByText(reply, { exact: true })).toBeVisible();
  await remote.kill();
  await expect(page.getByRole("heading", { name: "चौसर के जुड़ने पर यह लिंक खुलेगा" })).toBeVisible();
  await expect(page.getByText(reply, { exact: true })).toHaveCount(0);
  await remote.restart();
  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  await page.goBack();
  await expect(page.getByRole("heading", { name: "Local assistant", exact: true })).toBeVisible();
});

test("a link never signs in a new device and fails closed when its reader is revoked", async ({
  host,
  browser,
  page,
}) => {
  const { ws, agent, chat } = await setup(host);
  const target = new URL(`/chat/${chat}`, host.url);
  target.search = new URLSearchParams({
    "chat-link": "1",
    server: host.url,
    workspace: ws,
    agent,
  }).toString();
  const forged = new URL(target);
  forged.hash = `token=${host.token}`;
  await page.goto(forged.href);
  await expect(page).toHaveURL(target.href);
  await expect(page.getByRole("heading", { name: "This link is unavailable" })).toBeVisible();
  expect(await page.evaluate(() => localStorage.getItem("chausar.servers"))).toBeNull();

  const { code } = (await host.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const paired = await fetch(host.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(paired.ok).toBe(true);
  const { ok } = (await paired.json()) as { ok: { device_id: string; token: string } };
  const viewer = await browser.newContext();
  try {
    const reader = await viewer.newPage();
    await reader.goto(`${host.url}/#token=${ok.token}`);
    await reader.goto(target.href);
    await expect(reader.getByRole("heading", { name: title, exact: true })).toBeVisible();
    await expect(reader.getByText(reply, { exact: true })).toBeVisible();
    await host.call("devices.revoke", { id: ok.device_id });
    await expect(reader.getByRole("heading", { name: "This link is unavailable" })).toBeVisible();
    await expect(reader.getByText(reply, { exact: true })).toHaveCount(0);
  } finally {
    await viewer.close();
  }
});

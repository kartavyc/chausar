import type { Page } from "@playwright/test";
import type { Agent, Conversation, Me } from "../../src/contracts";
import { computers, desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const desktop = "http://tauri.localhost";
const composer = (page: Page, name: string) =>
  page.getByRole("textbox", { name: "Message " + name, exact: true });

type Entry = { key: string; name: string };
type Report = { scope: number; entries: Entry[] | null };
type TrayWindow = Window & {
  recentCommand(report?: Report): Promise<unknown>;
  pickRecent(key: string): number;
};

// Stand in for the native tray, never for the UI's list, access checks or route.
// A menu click can only return a key published by the focused webview.
function tray() {
  let focused: Page;
  let scope = 0;
  let entries: Entry[] | null = null;
  async function focus(page: Page) {
    focused = page;
    scope++;
    entries = null;
    await page.bringToFront();
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  }
  async function open(page: Page, label: string, path: string, ask = false) {
    await focus(page);
    await page.exposeFunction("recentCommand", (report?: Report) => {
      if (page !== focused) return null;
      if (!report) return scope;
      if (report.scope === scope) entries = report.entries;
    });
    await page.addInitScript(
      ({ label, ask }) => {
        Object.defineProperty(navigator, "platform", { value: "MacIntel" });
        if (ask) {
          Object.assign(window, { __CHAUSAR_TRAY_WINDOW__: true, __CHAUSAR_SCREEN_PICKER__: true });
          if (!sessionStorage.getItem("chausar.tray.started")) {
            sessionStorage.setItem("chausar.tray.started", "1");
            Object.assign(window, { __CHAUSAR_TRAY__: { screen: true } });
          }
        }
        const recent = (window as unknown as TrayWindow).recentCommand;
        const listeners = new Set<(event: { payload: string }) => void>();
        Object.assign(window, {
          pickRecent(payload: string) {
            listeners.forEach((receive) => receive({ payload }));
            return listeners.size;
          },
          __TAURI__: {
            webview: { getCurrentWebview: () => ({ label }) },
            core: {
              invoke: async (name: string, args?: { report: Report }) => {
                if (name === "tray_recent_scope") return recent();
                if (name === "tray_recent_report") return recent(args!.report);
                if (name === "select_screen") {
                  const canvas = document.createElement("canvas");
                  canvas.getContext("2d")!.fillRect(0, 0, 300, 150);
                  const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
                  return blob.arrayBuffer();
                }
                throw Error(name);
              },
            },
            event: {
              listen: async (
                name: string,
                receive: (event: { payload: string }) => void,
                options?: { target: string },
              ) => {
                if (name !== "tray-recent-agent" || options?.target !== label) return () => {};
                listeners.add(receive);
                return () => listeners.delete(receive);
              },
            },
          },
        });
      },
      { label, ask },
    );
    await page.goto(desktop + path);
  }
  async function entry(name: string, previous?: Entry) {
    const find = () => entries?.find((item) => item.name === name && item.key !== previous?.key);
    await expect.poll(find).toEqual({ name, key: expect.stringMatching(/^[a-f0-9]{32}$/) });
    return find()!;
  }
  async function select({ key }: Entry) {
    await focused.bringToFront();
    const delivered = await focused.evaluate((key) => (window as unknown as TrayWindow).pickRecent(key), key);
    expect(delivered).toBe(1);
  }
  return { open, focus, entry, select, names: () => entries?.map((item) => item.name) };
}

async function chat(app: Stage, workspace: string, agent: string, title: string) {
  return (await app.call("conversations.create", { agent_ids: [agent], title }, workspace)) as Conversation;
}

test("Recent agents reopens the latest writable chat and its draft on the last focused desk", async ({
  app,
  page,
  context,
}) => {
  const workspace = await app.workspace("Paper workshop");
  const agent = (await app.call("agents.create", { name: "Rhea" }, workspace)) as Agent;
  const other = (await app.call("agents.create", { name: "Ira" }, workspace)) as Agent;
  const older = await chat(app, workspace, agent.id, "Previous order");
  const target = await chat(app, workspace, agent.id, "Current order");
  const source = await chat(app, workspace, other.id, "Packing list");
  await desktopComputers(page, app, workspace, []);
  const menu = tray();
  await menu.open(page, "main", "/chat/" + older.id);
  await composer(page, agent.name).fill("Only on the original desk");
  const original = await menu.entry(agent.name);

  const first = await context.newPage();
  await menu.open(first, "main-1", "/chat/" + target.id);
  await composer(first, agent.name).fill("Check the blue paper");
  await first.close();

  const reopened = await context.newPage();
  await reopened.setViewportSize({ width: 480, height: 800 });
  await menu.open(reopened, "main-2", "/chat/" + source.id);
  await composer(reopened, other.name).fill("Count the boxes");
  // Give the older window a turn, then switch back without reloading either desk.
  await menu.focus(page);
  await menu.entry(agent.name, original);
  await menu.focus(reopened);
  const item = await menu.entry(agent.name);
  await menu.select(item);
  await expect(reopened).toHaveURL(desktop + "/chat/" + target.id);
  const editor = composer(reopened, agent.name);
  await expect(editor).toHaveValue("Check the blue paper");
  await expect(editor).toBeEditable();
  await expect(editor).toBeFocused();
  // Reselecting the mounted chat cannot rely on the composer's initial auto-focus.
  await editor.blur();
  await expect(editor).not.toBeFocused();
  await menu.select(item);
  await expect(editor).toBeFocused();
  await reopened.keyboard.press("End");
  await reopened.keyboard.type(" rolls");
  await expect(editor).toHaveValue("Check the blue paper rolls");
  await menu.select(await menu.entry(other.name));
  await expect(reopened).toHaveURL(desktop + "/chat/" + source.id);
  await expect(composer(reopened, other.name)).toHaveValue("Count the boxes");
  await expect(composer(reopened, other.name)).toBeFocused();
  // Archive after publication. The earlier chat for this agent is still open,
  // but a stale click must not silently substitute it for the one reviewed.
  await app.call("conversations.archive", { id: target.id }, workspace);
  await menu.select(item);
  await expect(
    reopened.getByText("This chat is unavailable here. Check the active workspace.", { exact: true }),
  ).toBeVisible();
  await menu.entry(agent.name, item);
  await expect(reopened).toHaveURL(desktop + "/chat/" + source.id);
  await expect(composer(reopened, other.name)).toHaveValue("Count the boxes");
  await expect(page).toHaveURL(desktop + "/chat/" + older.id);
  await expect(composer(page, agent.name)).toHaveValue("Only on the original desk");
  for (const { id } of [older, target, source])
    expect(await app.call("messages.list", { conversation_id: id }, workspace)).toEqual([]);
});

test("a menu item published before a member became read-only cannot open that chat", async ({
  app,
  fresh,
  page,
}) => {
  const { host, there, remoteAgent, link } = await computers(page, app, fresh, "member");
  const member = caller(fresh.url, link.token);
  const { device_id } = (await member("people.me", {}, there)) as Me;
  const grant = (level: "chat" | "view") =>
    fresh.call("devices.set_agents", {
      id: device_id,
      workspace_id: there,
      agents: { [remoteAgent.id]: level },
    });
  await grant("chat");
  const target = await chat(fresh, there, remoteAgent.id, "Review proofs");
  const menu = tray();
  await menu.open(page, "main", "/chat/new");
  await page.getByRole("navigation", { name: "Computers" }).getByRole("button", { name: host }).click();
  const item = await menu.entry("Studio");
  const before = page.url();
  await grant("view");
  expect(await member("conversations.get", { id: target.id }, there)).toMatchObject({ agent_access: "view" });
  // Changing the grant closes the old connection. Deliver its delayed event
  // after the desk reconnects and publishes a fresh menu for the same reader.
  await expect.poll(menu.names).toEqual([]);
  await menu.select(item);
  await expect(page).toHaveURL(before);
  await expect(composer(page, "Studio")).toHaveCount(0);
});

test("Ask about screen starts a one-use composer without replacing the ordinary new-chat draft", async ({
  app,
  page,
  context,
}) => {
  const workspace = await app.workspace("Paper workshop");
  await desktopComputers(page, app, workspace, []);
  const menu = tray();
  await menu.open(page, "main", "/chat/new");
  const original = composer(page, "Chausar");
  await original.fill("Keep my regular draft");
  const ask = await context.newPage();
  let uploads = 0;
  ask.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  await menu.open(ask, "main-1", "/", true);
  await expect(ask).toHaveURL(desktop + "/chat/new");
  const editor = composer(ask, "Chausar");
  await expect(editor).toHaveValue("");
  await ask.getByRole("button", { name: "Select an area" }).click();
  const dialog = ask.getByRole("dialog", { name: "Ask about screen" });
  await expect(dialog).toContainText("Workspace: Paper workshop");
  await dialog.getByRole("textbox").fill("What does this show?");
  await dialog.getByRole("button", { name: "Add to message" }).click();
  await expect(editor).toHaveValue("What does this show?");
  const remove = ask.getByRole("button", { name: "Remove Screen selection.png" });
  await expect(remove).toBeVisible();
  await expect(original).toHaveValue("Keep my regular draft");
  expect(await ask.evaluate(() => JSON.stringify(localStorage).includes("What does this show?"))).toBe(false);
  await remove.click();
  await ask.reload();
  await expect(editor).toHaveValue("Keep my regular draft");
  await expect(ask.getByRole("heading", { name: "Ask about screen" })).toHaveCount(0);
  expect(uploads).toBe(0);
  expect(await app.call("conversations.list", {}, workspace)).toEqual([]);
});

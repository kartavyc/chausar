import type { Page } from "@playwright/test";
import type { Agent, AgentUpdate, Conversation, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { openSidebarTools } from "./sidebar-tools";
import { expect, test, type Stage } from "./fixtures";

const words = {
  en: {
    sidebar: "open",
    nav: "Main",
    trigger: "More for Ira",
    mute: "Mute agent notifications",
    unmute: "Unmute agent notifications",
    muted: "Agent notifications muted",
    all: "Whenever it finishes or needs me",
    needsYou: "Only when it needs me",
  },
  hi: {
    sidebar: "rail",
    nav: "मुख्य",
    trigger: "Ira के लिए और",
    mute: "एजेंट की सूचनाएँ बंद करें",
    unmute: "एजेंट की सूचनाएँ फिर चालू करें",
    muted: "एजेंट की सूचनाएँ बंद हैं",
    all: "जब भी काम पूरा हो या मेरी ज़रूरत हो",
    needsYou: "सिर्फ़ जब इसे मेरी ज़रूरत हो",
  },
} as const;

const rowFor = (page: Page, nav: string) =>
  page.getByRole("navigation", { name: nav, exact: true }).getByRole("button", { name: "Ira", exact: true });
const item = (page: Page, label: string) =>
  page.getByRole("menuitem").filter({ has: page.getByText(label, { exact: true }) });
const getAgent = (app: Stage, workspace: string, id: string) =>
  app.call("agents.get", { id }, workspace) as Promise<Agent>;

for (const language of ["en", "hi"] as const) {
  test(`desktop ${language} sidebar mutes and restores one agent with the keyboard`, async ({
    app,
    page,
  }) => {
    const w = words[language];
    const workspace = await app.workspace("Sample proof room");
    const other = await app.workspace("Sample bindery");
    const source = (await app.call(
      "agents.create",
      { name: "Ira", notify: "everything" },
      workspace,
    )) as Agent;
    const teammate = (await app.call(
      "agents.create",
      { name: "Nila", notify: "everything" },
      workspace,
    )) as Agent;
    const elsewhere = (await app.call(
      "agents.create",
      { name: "Ira", notify: "everything" },
      other,
    )) as Agent;
    const chat = (await app.call(
      "conversations.create",
      { title: "Proof notes", agent_ids: [source.id] },
      workspace,
    )) as Conversation;
    const unrelated = (await app.call(
      "conversations.create",
      { title: "Binding notes", agent_ids: [teammate.id] },
      workspace,
    )) as Conversation;
    const pauses = () =>
      Promise.all(
        [chat, unrelated].map(({ id }) => app.call("conversations.alert_pause", { id }, workspace)),
      );
    const before = await pauses();

    await desktopComputers(page, app, workspace, []);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript(
      ({ language, sidebar }) => {
        localStorage.setItem("chausar.prefs", JSON.stringify({ language, sidebar }));
      },
      { language, sidebar: w.sidebar },
    );
    const path = "http://tauri.localhost/chat/" + chat.id;
    await page.goto(path);
    await openSidebarTools(page, language);
    const draft = page.locator("[data-chat-main] textarea[data-message]");
    await draft.fill("Sample notes for the next proof");
    const row = rowFor(page, w.nav);
    await row.press("Shift+F10");
    const mute = item(page, w.mute);
    await expect(mute).toContainText(w.all);
    await mute.press("Enter");
    await expect.poll(() => getAgent(app, workspace, source.id)).toMatchObject({ notify: "nothing" });
    await expect(row).toHaveAccessibleDescription(w.muted);
    await expect(page.getByRole("button", { name: w.trigger, exact: true })).toBeFocused();
    expect(await getAgent(app, workspace, teammate.id)).toMatchObject({ notify: "everything" });
    expect(await getAgent(app, other, elsewhere.id)).toMatchObject({ notify: "everything" });
    expect(await pauses()).toEqual(before);

    await row.press("Shift+F10");
    const unmute = item(page, w.unmute);
    await expect(unmute).toContainText(w.all);
    await expect(unmute).toBeEnabled();
    await unmute.press("Enter");
    await expect.poll(() => getAgent(app, workspace, source.id)).toMatchObject({ notify: "everything" });
    await expect(row).not.toHaveAccessibleDescription(w.muted);
    await expect(draft).toHaveValue("Sample notes for the next proof");
    await expect(page).toHaveURL(path);

    await row.press("Shift+F10");
    await expect(mute).toBeEnabled();
    await mute.press("Enter");
    await expect(row).toHaveAccessibleDescription(w.muted);
    await page.reload();
    await expect(row).toHaveAccessibleDescription(w.muted);
    await row.press("Shift+F10");
    await expect(unmute).toContainText(w.needsYou);
    await unmute.press("Enter");
    await expect.poll(() => getAgent(app, workspace, source.id)).toMatchObject({ notify: "needs_you" });
    expect(await pauses()).toEqual(before);
  });
}

test("the sidebar refreshes a stale choice without silently overwriting it", async ({ app, page }) => {
  const workspace = await app.workspace("Sample lettering desk");
  const source = (await app.call("agents.create", { name: "Ira", notify: "everything" }, workspace)) as Agent;
  await desktopComputers(page, app, workspace, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  const writes: AgentUpdate[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage(async (raw) => {
      const request = JSON.parse(String(raw));
      if (
        request.op === "agents.update" &&
        request.workspace === workspace &&
        request.input.id === source.id
      ) {
        writes.push(request.input);
        if (writes.length === 1) {
          await app.call(
            "agents.update",
            { id: source.id, notify: "needs_you", expected_notify: "everything" },
            workspace,
          );
        }
      }
      host.send(raw);
    });
  });
  await page.goto("http://tauri.localhost/chat/new");
  await openSidebarTools(page);
  const row = rowFor(page, words.en.nav);
  const mute = item(page, words.en.mute);
  await row.press("Shift+F10");
  await expect(mute).toContainText(words.en.all);
  await mute.press("Enter");
  await expect(
    page.getByText("The agent’s notification level changed. Check the menu before trying again.", {
      exact: true,
    }),
  ).toBeVisible();
  expect(await getAgent(app, workspace, source.id)).toMatchObject({ notify: "needs_you" });
  expect(writes).toEqual([{ id: source.id, notify: "nothing", expected_notify: "everything" }]);

  await row.press("Shift+F10");
  await expect(mute).toContainText(words.en.needsYou);
  await expect(mute).toBeEnabled();
  await mute.press("Enter");
  await expect(row).toHaveAccessibleDescription(words.en.muted);
  expect(writes[1]).toEqual({ id: source.id, notify: "nothing", expected_notify: "needs_you" });
});

test("a paired member with manage access cannot mute or unmute from the sidebar", async ({ app, page }) => {
  const workspace = await app.workspace("Sample sheet room");
  const source = (await app.call("agents.create", { name: "Ira", notify: "nothing" }, workspace)) as Agent;
  const pair = (await app.call("devices.pair_start", { role: "member", workspaces: [workspace] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code: pair.code, name: "Sample desk" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await app.call(
    "devices.set_agents",
    { id: ok.device_id, workspace_id: workspace, agents: { [source.id]: "manage" } },
    workspace,
  );
  await desktopComputers(page, { ...app, token: ok.token }, workspace, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("http://tauri.localhost/chat/new");
  await openSidebarTools(page);
  const row = rowFor(page, words.en.nav);
  await row.press("Shift+F10");
  await expect(page.getByRole("menu", { name: words.en.trigger, exact: true })).toBeVisible();
  await expect(item(page, words.en.mute)).toHaveCount(0);
  await expect(item(page, words.en.unmute)).toHaveCount(0);
  expect(await getAgent(app, workspace, source.id)).toMatchObject({ notify: "nothing" });
});

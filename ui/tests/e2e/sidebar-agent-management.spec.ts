import type { Page } from "@playwright/test";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { openSidebarTools } from "./sidebar-tools";
import { expect, test, type Stage } from "./fixtures";

const words = {
  en: {
    sidebar: "open",
    nav: "Main",
    more: "More",
    trigger: "More for Ira",
    edit: "Edit details",
    job: "Job",
    about: "About",
    manage: "Manage agent",
    notifications: "Notifications",
    never: /^Never/,
    save: "Save notification level",
    voices: "Reply voices",
    full: "Open in full",
    hidden: "Hidden and archived agents",
    hide: "Keep out of the list",
    show: "Show in the list",
    archive: "Archive",
    archiveTitle: "Archive Ira?",
    restore: "Bring back",
    remove: "Delete",
    review: "Delete Ira?",
    again: "Review again",
    cancel: "Cancel",
  },
  hi: {
    sidebar: "rail",
    nav: "मुख्य",
    more: "और",
    trigger: "Ira के लिए और",
    edit: "विवरण बदलें",
    job: "काम",
    about: "किस बारे में",
    manage: "एजेंट संभालें",
    notifications: "सूचनाएँ",
    never: /^कभी नहीं/,
    save: "सूचना स्तर सहेजें",
    voices: "जवाब की आवाज़ें",
    full: "पूरा खोलें",
    hidden: "छिपे और संग्रह में रखे एजेंट",
    hide: "सूची से बाहर रखें",
    show: "सूची में दिखाएँ",
    archive: "संग्रह में रखें",
    archiveTitle: "Ira को संग्रह में रखें?",
    restore: "वापस लाएँ",
    remove: "हटाएँ",
    review: "Ira को हटाएँ?",
    again: "फिर से समीक्षा करें",
    cancel: "रद्द करें",
  },
} as const;
const create = (app: Stage, ws: string, name: string) =>
  app.call("agents.create", { name, notify: "needs_you" }, ws) as Promise<Agent>;
const chat = (app: Stage, ws: string, agent: Agent, title: string) =>
  app.call(
    "conversations.create",
    { title, kind: "direct", agent_ids: [agent.id] },
    ws,
  ) as Promise<Conversation>;

async function open(page: Page, app: Stage, language: keyof typeof words) {
  const ws = await app.workspace("Sample stationery desk");
  const agent = await create(app, ws, "Ira");
  const other = await create(app, ws, "Nila");
  const current = await chat(app, ws, other, "Binding notes");
  const elsewhere = await app.workspace("Sample print shop");
  const sameName = await create(app, elsewhere, "Ira");
  const w = words[language];
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.addInitScript(
    ({ language, sidebar }) => localStorage.setItem("chausar.prefs", JSON.stringify({ language, sidebar })),
    { language, sidebar: w.sidebar },
  );
  const path = "http://tauri.localhost/chat/" + current.id;
  await page.goto(path);
  await openSidebarTools(page, language);
  const draft = page.locator("[data-chat-main] textarea[data-message]");
  await draft.fill("Proof sample for Nila");
  const nav = page.getByRole("navigation", { name: w.nav, exact: true });
  const row = nav.getByRole("button", { name: "Ira", exact: true });
  const trigger = nav.getByRole("button", { name: w.trigger, exact: true });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const choose = async (name: string) => {
    await row.press("Shift+F10");
    await item(w.more).press("ArrowRight");
    await item(name).press("Enter");
  };
  const get = (a = agent) => app.call("agents.get", { id: a.id }, a.workspace_id);
  const unchanged = async () => {
    await expect(draft).toHaveValue("Proof sample for Nila");
    for (const otherAgent of [other, sameName])
      expect(await get(otherAgent)).toMatchObject({
        name: otherAgent.name,
        hidden: false,
        state: "active",
        notify: "needs_you",
      });
  };
  return { w, ws, agent, get, path, nav, row, item, trigger, choose, unchanged };
}

for (const language of ["en", "hi"] as const) {
  test(`desktop ${language} opens the selected agent's editor, management and notification level beside another chat`, async ({
    app,
    page,
  }) => {
    const { w, agent, get, path, choose, unchanged } = await open(page, app, language);
    const panel = page.locator("[data-panel]");
    const tab = (name: string) => panel.getByRole("radio", { name, exact: true });
    await choose(w.edit);
    await expect(tab(w.about)).toBeFocused();
    const job = panel.getByRole("textbox", { name: w.job, exact: true });
    await job.fill("Check proofs");
    await job.press("Tab");
    await expect.poll(() => get()).toMatchObject({ role: "Check proofs" });
    await choose(w.manage);
    await expect(tab(w.manage)).toBeChecked();
    await expect(panel.getByRole("button", { name: w.remove, exact: true })).toBeVisible();
    await choose(w.notifications);
    await expect(tab(w.notifications)).toBeChecked();
    await expect(tab(w.notifications)).toBeFocused();
    expect(new URL(page.url()).searchParams.get("panel")).toBe("agent-settings:" + agent.id);
    expect(page.url().split("?")[0]).toBe(path);
    await expect(panel.getByText(w.voices, { exact: true })).toHaveCount(0);
    await panel.getByRole("radio", { name: w.never }).click();
    await panel.getByRole("button", { name: w.save, exact: true }).click();
    await expect.poll(() => get()).toMatchObject({ notify: "nothing" });
    await unchanged();
    await panel.getByRole("button", { name: w.full, exact: true }).click();
    await expect(page).toHaveURL("http://tauri.localhost/agents/" + agent.id + "?tab=notifications");
    const main = page.getByRole("main");
    await expect(main.getByRole("radio", { name: w.never })).toBeChecked();
    await expect(main.getByText(w.voices, { exact: true })).toHaveCount(0);
  });

  test(`desktop ${language} hides, brings back and reviews archive and deletion without losing another draft`, async ({
    app,
    page,
  }) => {
    test.setTimeout(60_000);
    const { w, ws, agent, get, path, nav, row, item, trigger, choose, unchanged } = await open(
      page,
      app,
      language,
    );
    const recovery = nav.getByRole("button", { name: w.hidden, exact: true });
    const recover = async (action: string) => {
      await expect(row).toHaveCount(0);
      await recovery.press("Enter");
      await item("Ira").press("ArrowRight");
      await item(action).press("Enter");
      await expect(row).toBeVisible();
      await expect.poll(() => get()).toMatchObject({ hidden: false, state: "active" });
    };
    await choose(w.hide);
    await expect.poll(() => get()).toMatchObject({ hidden: true, state: "active" });
    await recover(w.show);
    await choose(w.archive);
    const archive = page.getByRole("dialog", { name: w.archiveTitle });
    await expect(archive).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(trigger).toBeFocused();
    expect(await get()).toMatchObject({ state: "active" });
    await choose(w.archive);
    await app.call("agents.update", { id: agent.id, role: "New job" }, ws);
    await archive.getByRole("button", { name: w.archive, exact: true }).click();
    await expect(archive).toHaveCount(0);
    expect(await get()).toMatchObject({ state: "active", role: "New job" });
    await choose(w.archive);
    await archive.getByRole("button", { name: w.archive, exact: true }).click();
    await expect.poll(() => get()).toMatchObject({ state: "archived" });
    await recover(w.restore);

    await chat(app, ws, agent, "Private proof");
    await choose(w.remove);
    const review = page.getByRole("dialog", { name: w.review });
    await expect(review.getByText(/Private proof/)).toBeVisible();
    await review.getByRole("button", { name: w.cancel, exact: true }).click();
    await expect(trigger).toBeFocused();
    expect(await get()).toMatchObject({ id: agent.id });
    await choose(w.remove);
    await expect(review.getByText(/Private proof/)).toBeVisible();
    const added = await chat(app, ws, agent, "New print sample");
    const remove = review.getByRole("button", { name: w.remove, exact: true });
    await remove.click();
    await expect(remove).toHaveCount(0);
    await review.getByRole("button", { name: w.again, exact: true }).click();
    await expect(review.getByText(/New print sample/)).toBeVisible();
    await expect(review.getByRole("button", { name: w.cancel, exact: true })).toBeFocused();
    await remove.click();
    await expect(review).toHaveCount(0);
    await expect(row).toHaveCount(0);
    await expect(get()).rejects.toThrow();
    await expect(app.call("conversations.get", { id: added.id }, ws)).rejects.toThrow();
    await expect(page).toHaveURL(path);
    await unchanged();
  });
}

test("a paired owner loses an open sidebar review on downgrade and cannot revive it by reconnecting", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample press");
  const agent = await create(app, ws, "Ira");
  const { code } = (await app.call("devices.pair_start", {
    name: "Sample tablet",
    role: "owner",
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { device_id: string; token: string } };
  await desktopComputers(page, { ...app, token: ok.token }, ws, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("http://tauri.localhost/chat/new");
  await openSidebarTools(page);
  const row = page
    .getByRole("navigation", { name: "Main", exact: true })
    .getByRole("button", { name: "Ira", exact: true });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  const more = async () => {
    await row.press("Shift+F10");
    await item("More").press("ArrowRight");
  };
  await more();
  await item("Delete").press("Enter");
  const review = page.getByRole("dialog", { name: "Delete Ira?" });
  await expect(review.getByRole("button", { name: "Delete", exact: true })).toBeEnabled();
  await app.call("devices.set_role", { id: ok.device_id, role: "viewer", workspaces: [ws] });
  await expect(review).toHaveCount(0);
  await more();
  await expect(item("Chat history")).toBeVisible();
  for (const action of [
    "Delete",
    "Keep out of the list",
    "Edit details",
    "Notifications",
    "Archive",
    "Manage agent",
  ])
    await expect(item(action)).toHaveCount(0);
  await app.call("devices.set_role", { id: ok.device_id, role: "owner" });
  await expect(item("Chat history")).toHaveCount(0);
  await more();
  await expect(item("Delete")).toBeVisible();
  await expect(review).toHaveCount(0);
  expect(await app.call("agents.get", { id: agent.id }, ws)).toMatchObject({ state: "active" });
});

test("deleting the sidebar agent leaves its removed private chat and keeps a shared chat", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample bindery");
  const agent = await create(app, ws, "Ira");
  const other = await create(app, ws, "Nila");
  const current = await chat(app, ws, agent, "Private job");
  const shared = (await app.call(
    "conversations.create",
    { kind: "group", agent_ids: [agent.id, other.id], title: "Shared job" },
    ws,
  )) as Conversation;
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("http://tauri.localhost/chat/" + current.id);
  await openSidebarTools(page);
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  await nav.getByRole("button", { name: "Ira", exact: true }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "More", exact: true }).hover();
  await page.getByRole("menuitem", { name: "Delete", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Delete Ira?" });
  await expect(review.getByText("Shared job", { exact: true })).toBeVisible();
  await review.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page).toHaveURL("http://tauri.localhost/agents");
  await expect(app.call("conversations.get", { id: current.id }, ws)).rejects.toThrow();
  expect(await app.call("conversations.get", { id: shared.id }, ws)).toMatchObject({ agent_ids: [other.id] });
});

test("switching workspace dismisses a sidebar menu even with a namesake in the new workspace", async ({
  app,
  page,
}) => {
  const first = await app.workspace("Sample paper shop");
  const second = await app.workspace("Sample pencils");
  const original = await create(app, first, "Ira");
  const next = await create(app, second, "Ira");
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/chat/new", first);
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const row = nav.getByRole("button", { name: "Ira", exact: true });
  const more = page.getByRole("menuitem", { name: "More", exact: true });
  await row.press("Shift+F10");
  await more.press("ArrowRight");
  await expect(page.getByRole("menuitem", { name: "Delete", exact: true })).toBeVisible();
  await nav.getByRole("button", { name: /^Workspace: / }).click();
  await page.getByRole("menuitemcheckbox", { name: /Sample pencils/ }).click();
  await expect(nav.getByRole("button", { name: /^Workspace: Sample pencils/ })).toBeVisible();
  await expect(more).toHaveCount(0);
  await row.press("Shift+F10");
  await more.press("ArrowRight");
  await page.getByRole("menuitem", { name: "Notifications", exact: true }).press("Enter");
  await expect(
    page.locator("[data-panel]").getByRole("radio", { name: "Notifications", exact: true }),
  ).toBeChecked();
  expect(new URL(page.url()).searchParams.get("panel")).toBe("agent-settings:" + next.id);
  await page
    .locator("[data-panel]")
    .getByRole("radio", { name: /^Never/ })
    .click();
  await page.getByRole("button", { name: "Save notification level", exact: true }).click();
  await expect
    .poll(() => app.call("agents.get", { id: next.id }, second))
    .toMatchObject({ notify: "nothing" });
  expect(await app.call("agents.get", { id: original.id }, first)).toMatchObject({
    notify: "needs_you",
    hidden: false,
    state: "active",
  });
});

test("hiding the selected recipient protects their unsent draft and showing them restores it", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Sample pencil desk");
  const agent = await create(app, ws, "Ira");
  await page.setViewportSize({ width: 1440, height: 900 });
  const path = "/chat/new?with=" + agent.id;
  await app.open(page, path, ws);
  const draft = page.locator("[data-chat-main] textarea[data-message]");
  await draft.fill("Check the paper colour");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
  await nav.getByRole("button", { name: "Ira", exact: true }).press("Shift+F10");
  await item("More").press("ArrowRight");
  await item("Keep out of the list").press("Enter");
  await page.getByRole("button", { name: "Review recipients", exact: true }).click();
  await expect(page.getByRole("textbox", { name: "Original draft" })).toHaveValue("Check the paper colour");
  await nav.getByRole("button", { name: "Hidden and archived agents", exact: true }).press("Enter");
  await item("Ira").press("ArrowRight");
  await item("Show in the list").press("Enter");
  await expect(draft).toHaveValue("Check the paper colour");
  await expect(page).toHaveURL(app.url + path);
  expect(await app.call("conversations.list", { agent_id: agent.id }, ws)).toEqual([]);
});

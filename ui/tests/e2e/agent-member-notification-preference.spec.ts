import { openSidebarTools } from "./sidebar-tools";
import type { Agent, Conversation, Pairing } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

const wording = {
  en: {
    nav: "Main",
    muted: "Agent notifications muted",
    more: "More for this conversation",
    settings: "Agent settings",
    preference: "Your notice preference",
    inherit: /^Use workspace default/,
    needs: /^Only when it needs me/,
    all: /^Whenever it finishes or needs me/,
    never: /^Never/,
    save: "Save my notice preference",
    reload: "Reload saved preference",
    defaultNeeds: "Workspace default · Only when it needs me",
    defaultAll: "Workspace default · Whenever it finishes or needs me",
    currentNever: "Your current level · Never",
    currentAll: "Your current level · Whenever it finishes or needs me",
    shared: "When it may tell you",
  },
  hi: {
    nav: "मुख्य",
    muted: "एजेंट की सूचनाएँ बंद हैं",
    more: "इस बातचीत के लिए और",
    settings: "एजेंट की सेटिंग",
    preference: "सूचनाओं के लिए आपकी पसंद",
    inherit: /^कार्यक्षेत्र का डिफ़ॉल्ट अपनाएँ/,
    needs: /^सिर्फ़ जब इसे मेरी ज़रूरत हो/,
    all: /^जब भी काम पूरा हो या मेरी ज़रूरत हो/,
    never: /^कभी नहीं/,
    save: "सूचनाओं के लिए मेरी पसंद सहेजें",
    reload: "सहेजी गई पसंद फिर से लोड करें",
    defaultNeeds: "कार्यक्षेत्र का डिफ़ॉल्ट · सिर्फ़ जब इसे मेरी ज़रूरत हो",
    defaultAll: "कार्यक्षेत्र का डिफ़ॉल्ट · जब भी काम पूरा हो या मेरी ज़रूरत हो",
    currentNever: "आपका मौजूदा स्तर · कभी नहीं",
    currentAll: "आपका मौजूदा स्तर · जब भी काम पूरा हो या मेरी ज़रूरत हो",
    shared: "यह आपको कब बताए",
  },
} as const;

const read = "agents.notification_preference";
const save = "agents.set_notification_preference";

async function pairMember(app: Stage, workspace: string, agent: Agent, name: string) {
  const { code } = (await app.call("devices.pair_start", {
    name,
    role: "member",
    workspaces: [workspace],
  })) as Pairing;
  const response = await fetch(`${app.url}/api/pair`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  await app.call(
    "devices.set_agents",
    { id: ok.device_id, workspace_id: workspace, agents: { [agent.id]: "view" } },
    workspace,
  );
  return { ...ok, call: caller(app.url, ok.token) };
}

for (const language of ["en", "hi"] as const) {
  test(`a member with View can override notices and return to inheritance in ${language}`, async ({
    app,
    page,
  }) => {
    const w = wording[language];
    const workspace = await app.workspace("Sample letterpress room");
    const agent = (await app.call("agents.create", { name: "Ira", notify: "needs_you" }, workspace)) as Agent;
    const chat = (await app.call(
      "conversations.create",
      { agent_ids: [agent.id] },
      workspace,
    )) as Conversation;
    const member = await pairMember(app, workspace, agent, "Proof desk");
    const peer = await pairMember(app, workspace, agent, "Paper desk");
    const profile = () => app.call("agents.get", { id: agent.id }, workspace);
    const preference = () => member.call(read, { id: agent.id }, workspace);
    const peerPreference = () => peer.call(read, { id: agent.id }, workspace);
    const original = await profile();

    await desktopComputers(page, { ...app, token: member.token }, workspace, []);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    await page.goto(`http://tauri.localhost/chat/${chat.id}`);
    await openSidebarTools(page, language);
    await page.getByRole("main").getByRole("button", { name: w.more, exact: true }).press("Enter");
    await page.getByRole("menuitem", { name: w.settings, exact: true }).press("Enter");

    const row = page
      .getByRole("navigation", { name: w.nav, exact: true })
      .getByRole("button", { name: agent.name, exact: true });
    const panel = page.locator("[data-panel]");
    const group = panel.getByRole("radiogroup", { name: w.preference, exact: true });
    const inherit = group.getByRole("radio", { name: w.inherit });
    const needs = group.getByRole("radio", { name: w.needs });
    const all = group.getByRole("radio", { name: w.all });
    const never = group.getByRole("radio", { name: w.never });
    const saveButton = panel.getByRole("button", { name: w.save, exact: true });
    const reload = panel.getByRole("button", { name: w.reload, exact: true });
    await expect(inherit).toBeChecked();
    await expect(saveButton).toBeDisabled();
    await expect(panel.getByText(w.defaultNeeds, { exact: true })).toBeVisible();
    await expect(panel.getByRole("radiogroup", { name: w.shared, exact: true })).toHaveCount(0);

    await inherit.press("ArrowDown");
    await expect(needs).toBeChecked();
    await page.keyboard.press("ArrowDown");
    await expect(all).toBeChecked();
    await page.keyboard.press("ArrowDown");
    await expect(never).toBeChecked();
    expect(await preference()).toMatchObject({ mode: "inherit", effective_notify: "needs_you" });
    await page.keyboard.press("Tab");
    await expect(saveButton).toBeFocused();
    await saveButton.press("Enter");
    await expect.poll(preference).toMatchObject({ mode: "nothing", effective_notify: "nothing" });
    await expect(panel.getByText(w.currentNever, { exact: true })).toBeVisible();
    await expect(row).toHaveAccessibleDescription(w.muted);
    expect(await profile()).toEqual(original);
    expect(await peerPreference()).toMatchObject({ mode: "inherit", effective_notify: "needs_you" });

    await page.keyboard.press("Shift+Tab");
    await expect(never).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(all).toBeChecked();
    await page.keyboard.press("Tab");
    await expect(saveButton).toBeFocused();
    await app.call(
      "agents.update",
      { id: agent.id, notify: "everything", expected_notify: "needs_you" },
      workspace,
    );
    await expect(reload).toBeFocused();
    await expect(panel.getByText(w.defaultAll, { exact: true })).toBeVisible();
    await expect(panel.getByText(w.currentNever, { exact: true })).toBeVisible();
    await reload.press("Space");
    await expect(never).toBeChecked();
    await expect(never).toBeEnabled();
    await expect(saveButton).toBeFocused();

    await inherit.click();
    const { revision } = (await preference()) as { revision: string };
    await member.call(save, { id: agent.id, mode: "needs_you", revision }, workspace);
    // The other window's personal write has no shared event. The engine rejects the older revision.
    await expect(saveButton).toBeEnabled();
    await saveButton.press("Enter");
    await expect(reload).toBeFocused();
    await reload.press("Space");
    await expect(needs).toBeChecked();
    await expect(needs).toBeEnabled();
    await expect(saveButton).toBeFocused();
    await inherit.click();
    await saveButton.press("Space");
    await expect.poll(preference).toMatchObject({ mode: "inherit", effective_notify: "everything" });
    await expect(panel.getByText(w.currentAll, { exact: true })).toBeVisible();
    await expect(inherit).toBeChecked();
    await expect(row).toBeVisible();
    await expect(row).not.toHaveAccessibleDescription(w.muted);
    expect(await profile()).toMatchObject({ notify: "everything" });
    expect(await peerPreference()).toMatchObject({ mode: "inherit", effective_notify: "everything" });
  });
}

test("a member can start from a visible profile and loses the editor when its View grant is withdrawn", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Sample bindery");
  const visible = (await app.call("agents.create", { name: "Nila" }, workspace)) as Agent;
  const restricted = (await app.call("agents.create", { name: "Mira" }, workspace)) as Agent;
  const member = await pairMember(app, workspace, visible, "Binding desk");
  await desktopComputers(page, { ...app, token: member.token }, workspace, []);
  await page.setViewportSize({ width: 1440, height: 900 });

  const profile = `http://tauri.localhost/agents/${visible.id}`;
  const options = page.getByRole("radiogroup", { name: "Your notice preference" });
  const entry = page.getByRole("main").getByRole("button", { name: "Agent settings", exact: true });
  await page.goto(`${profile}?panel=agent-settings:${restricted.id}`);
  await expect(page.getByText("Agent settings are unavailable here.", { exact: true })).toBeVisible();
  await expect(options).toHaveCount(0);
  await expect(member.call(read, { id: restricted.id }, workspace)).rejects.toThrow();

  await page.goto(profile);
  await entry.press("Enter");
  await expect(options.getByRole("radio", { name: /^Use workspace default/ })).toBeChecked();
  await options.getByRole("radio", { name: /^Never/ }).click();
  await expect(page.getByRole("button", { name: "Save my notice preference" })).toBeEnabled();
  await app.call(
    "devices.set_agents",
    { id: member.device_id, workspace_id: workspace, agents: {} },
    workspace,
  );
  await expect(options).toHaveCount(0);
  await expect(entry).toHaveCount(0);
  await expect(member.call(read, { id: visible.id }, workspace)).rejects.toThrow();
  await expect(
    member.call(save, { id: visible.id, mode: "nothing", revision: "old-fixture" }, workspace),
  ).rejects.toThrow();
});

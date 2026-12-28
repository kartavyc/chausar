import type { Agent, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

const wording = {
  en: {
    more: "More for this conversation",
    settings: "Agent settings",
    show: "Show",
    notifications: "Notifications",
    level: "When it may tell you",
    needs: /^Only when it needs me/,
    all: /^Whenever it finishes or needs me/,
    never: /^Never/,
    save: "Save notification level",
    reload: "Load saved choice",
  },
  hi: {
    more: "इस बातचीत के लिए और",
    settings: "एजेंट की सेटिंग",
    show: "दिखाएँ",
    notifications: "सूचनाएँ",
    level: "यह आपको कब बताए",
    needs: /^सिर्फ़ जब इसे मेरी ज़रूरत हो/,
    all: /^जब भी काम पूरा हो या मेरी ज़रूरत हो/,
    never: /^कभी नहीं/,
    save: "सूचना स्तर सहेजें",
    reload: "सहेजा गया विकल्प लोड करें",
  },
} as const;

for (const language of ["en", "hi"] as const) {
  test(`agent settings can mute and restore notices using the keyboard in ${language}`, async ({
    app,
    page,
  }) => {
    const w = wording[language];
    const workspace = await app.workspace("Sample print room");
    const { id } = (await app.call(
      "agents.create",
      { name: "Ira", notify: "needs_you" },
      workspace,
    )) as Agent;
    const other = (await app.call(
      "agents.create",
      { name: "Nila", notify: "needs_you" },
      workspace,
    )) as Agent;
    const chat = (await app.call("conversations.create", { agent_ids: [id] }, workspace)) as Conversation;
    const get = (agentId = id) => app.call("agents.get", { id: agentId }, workspace);

    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    await app.open(page, `/chat/${chat.id}`, workspace);
    await page.getByRole("main").getByRole("button", { name: w.more, exact: true }).press("Enter");
    await page.getByRole("menuitem", { name: w.settings, exact: true }).press("Enter");

    const panel = page.locator("[data-panel]");
    const views = panel.getByRole("radiogroup", { name: w.show, exact: true });
    const selected = views.getByRole("radio", { checked: true });
    const notifications = views.getByRole("radio", { name: w.notifications, exact: true });
    await selected.press("ArrowRight");
    await expect(selected).toHaveAttribute("value", "preferences");
    await page.keyboard.press("ArrowRight");
    await expect(notifications).toBeChecked();
    await expect(notifications).toBeFocused();

    const group = panel.getByRole("radiogroup", { name: w.level });
    const needs = group.getByRole("radio", { name: w.needs });
    const all = group.getByRole("radio", { name: w.all });
    const never = group.getByRole("radio", { name: w.never });
    const save = panel.getByRole("button", { name: w.save, exact: true });
    const reload = panel.getByRole("button", { name: w.reload, exact: true });
    await expect(needs).toBeEnabled();
    await page.keyboard.press("Tab");
    await expect(needs).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(all).toBeChecked();
    await page.keyboard.press("ArrowDown");
    await expect(never).toBeChecked();
    const draft = panel.getByText(language === "hi" ? /^सहेजा गया विकल्प · / : /^Saved choice · /);
    await expect(draft).toBeVisible();
    expect(await get()).toMatchObject({ notify: "needs_you" });
    await page.keyboard.press("Tab");
    await expect(save).toBeFocused();
    await expect(save).toBeEnabled();
    await page.keyboard.press("Enter");
    await expect.poll(() => get()).toMatchObject({ notify: "nothing" });
    // The engine can commit before the editor finishes reloading the saved level.
    await expect(draft).toBeHidden();
    await expect(never).toBeEnabled();
    await expect(save).toBeFocused();

    // A second owner change arrives with an unsaved choice on screen.
    await page.keyboard.press("Shift+Tab");
    await expect(never).toBeFocused();
    await page.keyboard.press("ArrowUp");
    await expect(all).toBeChecked();
    await page.keyboard.press("Tab");
    await expect(save).toBeFocused();
    await app.call("agents.update", { id, notify: "needs_you", expected_notify: "nothing" }, workspace);
    await expect(reload).toBeFocused();
    await page.keyboard.press("Space");
    await expect(needs).toBeChecked();
    await expect(needs).toBeEnabled();
    await expect(save).toBeFocused();

    await page.keyboard.press("Shift+Tab");
    await expect(needs).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await expect(all).toBeChecked();
    await page.keyboard.press("Tab");
    await expect(save).toBeFocused();
    await expect(save).toBeEnabled();
    await page.keyboard.press("Space");
    await expect.poll(() => get()).toMatchObject({ notify: "everything" });
    expect(await get(other.id)).toMatchObject({ notify: "needs_you" });
  });
}

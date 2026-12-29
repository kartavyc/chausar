import type { Agent, Conversation } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { openSidebarTools } from "./sidebar-tools";
import { expect, test } from "./fixtures";

const layouts = [
  {
    language: "en",
    sidebar: "open",
    nav: "Main",
    trigger: "More for Ira",
    copyId: "Copy agent ID",
    makeCopy: "Make a copy",
    newName: "New agent name",
    create: "Create copy",
    created: "Agent copy created",
    draft: "Private notes for tomorrow's proof",
  },
  {
    language: "hi",
    sidebar: "rail",
    nav: "मुख्य",
    trigger: "Ira के लिए और",
    copyId: "एजेंट की आईडी कॉपी करें",
    makeCopy: "प्रति बनाएँ",
    newName: "नए एजेंट का नाम",
    create: "कॉपी बनाएँ",
    created: "एजेंट की कॉपी बन गई",
    draft: "कल के प्रूफ़ के लिए निजी मसौदा",
  },
] as const;

for (const words of layouts) {
  test(`desktop ${words.language} ${words.sidebar} keyboard menu copies the ID and saves a reviewed copy in place`, async ({
    app,
    page,
  }) => {
    const workspace = await app.workspace("Sample bindery");
    const other = await app.workspace("Sample print shop");
    const settings = { name: "Ira", instructions: "Review the sample proof.", skills: ["@none"] };
    const source = (await app.call("agents.create", settings, workspace)) as Agent;
    const otherAgent = (await app.call("agents.create", settings, other)) as Agent;
    const original = (await app.call(
      "conversations.create",
      { title: "Sample proof", agent_ids: [source.id] },
      workspace,
    )) as Conversation;
    const path = "http://tauri.localhost/chat/" + original.id;
    await desktopComputers(page, app, workspace, []);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.addInitScript(({ language, sidebar }) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, sidebar }));
      Object.defineProperty(navigator, "clipboard", {
        value: {
          writeText: async (id: string) => {
            document.documentElement.dataset.copiedAgent = id;
          },
        },
      });
    }, words);
    await page.goto(path);
    await openSidebarTools(page, words.language);
    const draft = page.locator("[data-chat-main] textarea[data-message]");
    await draft.fill(words.draft);

    const nav = page.getByRole("navigation", { name: words.nav, exact: true });
    const row = nav.getByRole("button", { name: source.name, exact: true });
    const trigger = nav.getByRole("button", { name: words.trigger, exact: true });
    const item = (name: string) => page.getByRole("menuitem", { name, exact: true });
    await row.press("Shift+F10");
    await item(words.copyId).press("Enter");
    await expect(page.locator("html")).toHaveAttribute("data-copied-agent", source.id);
    await expect(trigger).toBeFocused();

    await row.press("Shift+F10");
    await item(words.makeCopy).press("Enter");
    const dialog = page.getByRole("dialog", { name: words.makeCopy });
    const name = dialog.getByRole("textbox", { name: words.newName });
    await expect(name).toBeFocused();
    await name.fill("Nila");
    await dialog.getByRole("button", { name: words.create }).press("Enter");
    await expect(dialog).toHaveCount(0);
    await expect(page.getByText(words.created, { exact: true })).toBeVisible();
    await expect(trigger).toBeFocused();
    await expect(page).toHaveURL(path);
    await expect(draft).toHaveValue(words.draft);
    await expect(nav.getByRole("button", { name: "Nila", exact: true })).toBeVisible();

    const agents = (scope: string) => app.call("agents.list", {}, scope) as Promise<Agent[]>;
    const saved = (await agents(workspace)).filter((agent) => agent.name === "Nila");
    expect(saved).toMatchObject([
      { workspace_id: workspace, instructions: settings.instructions, skills: settings.skills },
    ]);
    const copy = saved[0]!;
    expect(copy.id).not.toBe(source.id);
    expect(await app.call("conversations.list", { agent_id: copy.id }, workspace)).toEqual([]);
    expect(await app.call("messages.list", { conversation_id: original.id }, workspace)).toEqual([]);
    expect((await agents(other)).filter((agent) => !agent.lead).map(({ id }) => id)).toEqual([otherAgent.id]);

    await page.reload();
    await expect(nav.getByRole("button", { name: "Nila", exact: true })).toBeVisible();
    await expect(draft).toHaveValue(words.draft);
  });
}

test("archiving the sidebar source closes a pending copy review before it can be submitted", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Sample layout desk");
  const source = (await app.call("agents.create", { name: "Amal" }, workspace)) as Agent;
  await desktopComputers(page, app, workspace, []);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("http://tauri.localhost/chat/new");
  await openSidebarTools(page);
  const draft = page.locator("[data-chat-main] textarea[data-message]");
  await draft.fill("A private layout draft");
  const row = page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "Amal", exact: true });
  await row.press("Shift+F10");
  await page.getByRole("menuitem", { name: "Make a copy", exact: true }).press("Enter");
  const dialog = page.getByRole("dialog", { name: "Make a copy" });
  await dialog.getByLabel("New agent name").fill("After proofs");
  await app.call("agents.archive", { id: source.id }, workspace);
  await expect(dialog).toHaveCount(0);
  await expect(row).toHaveCount(0);
  await expect(draft).toHaveValue("A private layout draft");
  expect(await app.call("agents.list", { include_archived: true }, workspace)).not.toEqual(
    expect.arrayContaining([expect.objectContaining({ name: "After proofs" })]),
  );
});

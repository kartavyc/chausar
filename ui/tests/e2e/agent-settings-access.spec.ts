import type { Page } from "@playwright/test";
import type { Agent, Conversation, Me, MemoryBudget } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

async function openSettings(page: Page) {
  await page.getByRole("main").getByRole("button", { name: "More for this conversation" }).press("Enter");
  await page.getByRole("menuitem", { name: "Agent settings", exact: true }).press("Enter");
}

const settingsViews = (page: Page) => page.getByRole("radiogroup", { name: "Show", exact: true });
const manage = (page: Page) => settingsViews(page).getByRole("radio", { name: "Manage agent", exact: true });

for (const width of [1440, 390]) {
  test(`an owner reaches saved permissions and private memory from chat at ${width}px`, async ({
    app,
    page,
  }) => {
    test.setTimeout(60_000);
    const ws = await app.workspace("Proofreading studio");
    const agent = (await app.call("agents.create", { name: "Ira", autonomy: "prepare" }, ws)) as Agent;
    const chat = (await app.call(
      "conversations.create",
      { kind: "direct", agent_ids: [agent.id] },
      ws,
    )) as Conversation;
    const getAgent = () => app.call("agents.get", { id: agent.id }, ws);
    const budget = () => app.call("memory.budget", { agent_id: agent.id }, ws) as Promise<MemoryBudget>;
    const chatPath = "/chat/" + chat.id;
    const profile = "/agents/" + agent.id;

    await page.setViewportSize({ width, height: 844 });
    await app.open(page, chatPath, ws);
    await openSettings(page);
    const views = settingsViews(page);
    const selected = views.getByRole("radio", { checked: true });
    await expect(selected).toHaveAccessibleName("About");
    for (const next of ["Preferences", "Notifications", "Manage agent"]) {
      await selected.press("ArrowRight");
      await expect(selected).toHaveAccessibleName(next);
      await expect(selected).toBeFocused();
    }
    const permission = page.getByRole("link", { name: "What it may do", exact: true });
    await page.keyboard.press("Tab");
    await expect(permission).toBeFocused();
    await permission.press("Enter");
    await expect(page).toHaveURL(app.url + profile + "?tab=may");

    const autonomy = page.getByRole("radio", { name: /^Runs it alone/ });
    const confirmation = page.getByRole("dialog", { name: "Let Ira do more?" });
    await autonomy.click();
    await expect(confirmation.getByText("Sending messages, without asking you")).toBeVisible();
    await confirmation.getByRole("button", { name: "Cancel", exact: true }).click();
    await expect(getAgent()).resolves.toMatchObject({ autonomy: "prepare" });
    await autonomy.click();
    await confirmation.getByRole("button", { name: "Allow it" }).click();
    await expect.poll(getAgent).toMatchObject({ autonomy: "autonomous" });

    await page.goBack();
    await expect(page).toHaveURL(new RegExp(chatPath + "\\?panel="));
    await manage(page).click();
    await page.getByRole("link", { name: "Folders it may use", exact: true }).click();
    await expect(page).toHaveURL(app.url + profile + "?tab=details");
    await expect(page.getByRole("heading", { name: "Folders it may use", exact: true })).toBeVisible();

    await page.goBack();
    await manage(page).click();
    await page.getByRole("link", { name: "What it knows", exact: true }).press("Enter");
    await expect(page).toHaveURL(app.url + profile + "?tab=knows");
    await page.getByRole("button", { name: "Add private note", exact: true }).click();
    const note = "Check the paper sample before setting the type.";
    const editor = page.getByRole("dialog", { name: "Add private note", exact: true });
    await editor.getByRole("textbox").fill(note);
    await editor.getByRole("button", { name: "Save private note", exact: true }).click();
    await expect.poll(budget).toMatchObject({ private: 1, retained: 1 });
    await page.reload();
    await expect(page.getByText(note, { exact: true })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  });
}

test("agent deletion from the narrow chat sheet requires review and preserves shared chat", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Printing studio");
  const agent = (await app.call("agents.create", { name: "Mira" }, ws)) as Agent;
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Private proofs", kind: "direct", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const shared = (await app.call(
    "conversations.create",
    { title: "Print schedule", kind: "group", agent_ids: [agent.id, lead.id] },
    ws,
  )) as Conversation;
  const getAgent = () => app.call("agents.get", { id: agent.id }, ws);
  const getChat = (id: string) => app.call("conversations.get", { id }, ws);

  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + chat.id, ws);
  await openSettings(page);
  await manage(page).click();
  const remove = page.getByRole("button", { name: "Delete", exact: true });
  await remove.press("Enter");
  const review = page.getByRole("dialog", { name: "Delete Mira?", exact: true });
  await expect(review.getByText("Private proofs", { exact: false })).toBeVisible();
  await expect(review.getByText("Print schedule", { exact: true })).toBeVisible();
  await review.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(remove).toBeFocused();
  await expect(getAgent()).resolves.toMatchObject({ id: agent.id });
  await expect(getChat(chat.id)).resolves.toMatchObject({ id: chat.id });

  await remove.press("Enter");
  await review.getByRole("button", { name: "Delete", exact: true }).click();
  await expect(page).toHaveURL(app.url + "/agents");
  await expect(getAgent()).rejects.toThrow("That agent no longer exists.");
  await expect(getChat(chat.id)).rejects.toThrow("That conversation no longer exists.");
  await expect(getChat(shared.id)).resolves.toMatchObject({ id: shared.id, agent_ids: [lead.id] });
});

test("a member's chat settings expose only personal notices and close access when View is revoked", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Bookbinding studio");
  const agent = (await app.call("agents.create", { name: "Nila", notify: "needs_you" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { kind: "direct", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const member = await pairMember(app, ws);
  const { device_id } = (await member.call("people.me", {}, ws)) as Me;
  const setAccess = (agents: Record<string, "view">) =>
    app.call("devices.set_agents", { id: device_id, workspace_id: ws, agents }, ws);
  await setAccess({ [agent.id]: "view" });

  await desktopComputers(page, { ...app, token: member.token }, ws, []);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("http://tauri.localhost/chat/" + chat.id);
  await openSettings(page);
  const notices = page.getByRole("radiogroup", { name: "Your notice preference" });
  await expect(notices).toBeVisible();
  await expect(settingsViews(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Open in full", exact: true })).toHaveCount(0);
  await expect(
    page.getByRole("link", { name: /What it may do|What it knows|Folders it may use/ }),
  ).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Delete", exact: true })).toHaveCount(0);
  await notices.getByRole("radio", { name: /^Never/ }).click();
  await page.getByRole("button", { name: "Save my notice preference", exact: true }).click();
  const preference = () => member.call("agents.notification_preference", { id: agent.id }, ws);
  await expect.poll(preference).toMatchObject({ mode: "nothing", effective_notify: "nothing" });
  await expect(app.call("agents.get", { id: agent.id }, ws)).resolves.toMatchObject({ notify: "needs_you" });

  await setAccess({});
  await expect(notices).toHaveCount(0);
  await expect(preference()).rejects.toThrow();
});

test("chat preferences keep voice choices local and follow the agent’s current email rules", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Proofreading studio");
  const create = (name: string) =>
    app.call("agents.create", { name, autonomy: "prepare" }, ws) as Promise<Agent>;
  const ira = await create("Ira");
  const sam = await create("Sam");
  const rule = async (id: string, title: string) =>
    app.call(
      "permissions.save",
      {
        policy: { title, rule: "ask", scope: { agent_ids: [id], tools: ["inbox.send"] } },
      },
      ws,
    ) as Promise<{ id: string }>;
  const review = await rule(ira.id, "Review print proofs");
  await rule(sam.id, "Review illustrations");
  const chat = (await app.call(
    "conversations.create",
    { kind: "direct", agent_ids: [ira.id] },
    ws,
  )) as Conversation;
  await page.addInitScript(
    ({ url, token }) => {
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
      Object.defineProperty(window.speechSynthesis, "getVoices", {
        value: () => [
          { voiceURI: "local", name: "Studio", lang: "en-IN", localService: true },
          { voiceURI: "remote", name: "Internet", lang: "en-IN", localService: false },
        ],
      });
    },
    { url: app.url, token: app.token },
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + chat.id, ws);
  await openSettings(page);
  await settingsViews(page).getByRole("radio", { name: "Preferences" }).click();
  const voice = page.getByRole("combobox", { name: "Local reply voice" });
  await expect(voice.getByRole("option")).toHaveText(["Match reply language", "Studio · en-IN"]);
  await voice.selectOption({ label: "Studio · en-IN" });
  const keys = page.getByRole("region", { name: "Local scripts" });
  await expect(keys.getByRole("link", { name: "Manage client keys for this workspace" })).toHaveAttribute(
    "href",
    /settings\/client-keys$/,
  );
  const email = page.getByRole("region", { name: "Email sending" });
  await expect(email.getByText("Review print proofs")).toBeVisible();
  await expect(email).not.toContainText("Review illustrations");
  await app.call("permissions.remove", { id: review.id }, ws);
  await expect(email.getByText("Review print proofs")).toHaveCount(0);
  await expect(email.getByText("No saved rules for these email tools.")).toHaveCount(2);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.goto(app.url + "/agents/" + ira.id + "?tab=preferences");
  await expect(voice.locator("option:checked")).toHaveText("Studio · en-IN");
  await page.goto(app.url + "/agents/" + sam.id + "?tab=preferences");
  await expect(voice.locator("option:checked")).toHaveText("Match reply language");
  await expect(email.getByText("Review illustrations")).toBeVisible();
});

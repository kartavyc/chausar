import type { Page } from "@playwright/test";
import type { Agent, ChannelSettings, Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { parallelTest } from "./parallel-team";
import { png } from "./pictures";
import { caller } from "./seed";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const roster = (page: Page) => page.getByRole("dialog", { name: "Team and tasks", exact: true });

async function openRoster(page: Page) {
  await button(page, "Team and tasks").click();
  return roster(page);
}

async function setup(app: Stage) {
  const ws = await app.workspace("Paper workshop");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const add = (name: string, role: string) => app.call("agents.create", { name, role }, ws) as Promise<Agent>;
  const reviewer = await add("Asha Rao", "Print reviewer");
  const designer = await add("दीया", "पोस्टर की रूपरेखा");
  const agents = [lead.id, reviewer.id];
  const { id } = (await app.call(
    "conversations.create",
    { title: "Workshop planning", kind: "group", agent_ids: agents },
    ws,
  )) as Conversation;
  const get = () => app.call("conversations.get", { id }, ws) as Promise<Conversation>;
  return { ws, id, lead, reviewer, designer, agents, get };
}

test("a workspace with one agent can create a named channel and start a discussion", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("One-person studio");
  const { id: lead, name } = (await app.call("agents.lead", {}, ws)) as Agent;
  expect(await app.call("agents.list", {}, ws)).toHaveLength(1);
  await app.open(page, "/chat/new", ws);
  await button(page, "New team chat").click();
  const create = page.getByRole("dialog", { name: "New team chat", exact: true });
  const submit = create.getByRole("button", { name: "Create team chat", exact: true });
  await expect(submit).toBeDisabled();
  await expect(create.getByRole("checkbox", { name, exact: true })).toBeChecked();
  await create.getByLabel("Chat name").fill("Ceramics studio");
  await submit.click();

  await expect(page.getByRole("heading", { name: "Ceramics studio", exact: true })).toBeVisible();
  const [channel] = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(channel).toMatchObject({ kind: "group", title: "Ceramics studio", agent_ids: [lead] });
  await page.reload();
  await button(page, "Discussions").click();
  const discussions = page.getByRole("dialog", { name: "Discussions", exact: true });
  await discussions.getByLabel("Discussion name").fill("Kiln booking");
  await discussions.getByRole("button", { name: "Start discussion", exact: true }).click();
  await expect(button(page, "Back to Ceramics studio")).toBeVisible();
  const id = page.url().split("/chat/")[1];
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({
    kind: "group",
    channel_id: channel!.id,
    agent_ids: [lead],
  });
});

test("search, add and make an agent the first responder by keyboard", async ({ app, page }) => {
  const { ws, id, designer, agents, get } = await setup(app);
  await app.open(page, "/chat/" + id, ws);
  const dialog = await openRoster(page);
  const search = dialog.getByRole("searchbox", { name: "Search agents", exact: true });
  await search.fill("No such name");
  await expect(dialog.getByRole("status").filter({ hasText: "No matching agents" })).toBeVisible();
  await search.fill("पोस्टर");
  const candidate = dialog.getByRole("checkbox", { name: designer.name, exact: true });
  await expect(dialog.getByRole("checkbox")).toHaveCount(1);
  await search.press("Tab");
  await expect(candidate).toBeFocused();
  await page.keyboard.press("Space");
  await expect(candidate).toBeChecked();
  await page.keyboard.press("Tab");
  const promote = dialog.getByRole("button", { name: `Let ${designer.name} answer first`, exact: true });
  await expect(promote).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(candidate).toBeFocused();
  await expect(dialog.getByText("Answers first", { exact: true })).toBeVisible();
  expect(await get()).toMatchObject({ agent_ids: agents });
  await dialog.getByRole("button", { name: "Save team", exact: true }).press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await get()).toMatchObject({ agent_ids: [designer.id, ...agents] });
  await page.reload();
  await openRoster(page);
  await expect(dialog.getByRole("listitem").filter({ hasText: "Answers first" })).toContainText(
    designer.name,
  );
});

parallelTest(
  "confirm removing a working agent while the teammate finishes in the channel",
  async ({ page, team }) => {
    const { chat, runs, first, second } = team;
    const dialog = await openRoster(page);
    const remove = dialog.getByRole("checkbox", { name: first.agent.name, exact: true });
    const save = dialog.getByRole("button", { name: "Save team", exact: true });
    const review = page.getByRole("dialog", { name: "Remove agents from this chat?", exact: true });
    const keep = review.getByRole("button", { name: "Keep editing", exact: true });
    await remove.uncheck();
    await save.click();
    await expect(review.getByRole("listitem")).toHaveText(first.agent.name);
    await expect(review).toContainText("It stops current replies and assigned work");
    await expect(keep).toBeFocused();
    expect((await chat()).agent_ids).toEqual([first.agent.id, second.agent.id]);
    expect(first.agent.closed()).toBe(false);
    await page.keyboard.press("Escape");
    await expect(review).toHaveCount(0);
    await expect(save).toBeFocused();
    expect((await chat()).active).toHaveLength(2);

    await save.press("Enter");
    await review.getByRole("button", { name: "Remove and save", exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(review).toHaveCount(0);
    await expect.poll(first.agent.closed).toBe(true);
    expect(second.agent.closed()).toBe(false);
    expect(await chat()).toMatchObject({ kind: "group", agent_ids: [second.agent.id], active: [second.run] });
    second.agent.finish();
    await expect(second.article).toContainText(`${second.agent.name} finished the outline.`);
    await expect
      .poll(runs)
      .toEqual([
        expect.objectContaining({ id: second.run.id, state: "done" }),
        expect.objectContaining({ id: first.run.id, state: "stopped" }),
      ]);
  },
);

test("a roster change during removal review requires reopening the current team", async ({ app, page }) => {
  const { ws, id, lead, reviewer, designer, agents, get } = await setup(app);
  await app.open(page, "/chat/" + id, ws);
  const dialog = await openRoster(page);
  await dialog.getByRole("checkbox", { name: reviewer.name, exact: true }).uncheck();
  await dialog.getByRole("button", { name: "Save team", exact: true }).click();
  const review = page.getByRole("dialog", { name: "Remove agents from this chat?", exact: true });
  const confirm = review.getByRole("button", { name: "Remove and save", exact: true });
  await expect(confirm).toBeEnabled();
  const newer = [reviewer.id, lead.id, designer.id];
  await app.call("conversations.update", { id, expected_agents: agents, agent_ids: newer }, ws);
  await expect(review.getByRole("alert")).toContainText("The team changed elsewhere");
  await expect(confirm).toBeDisabled();
  await expect(
    app.call("conversations.update", { id, expected_agents: agents, agent_ids: [lead.id] }, ws),
  ).rejects.toThrow(/team or chat changed/i);
  expect(await get()).toMatchObject({ agent_ids: newer });
  await page.keyboard.press("Escape");
  await expect(dialog.getByRole("button", { name: "Save team", exact: true })).toBeDisabled();
  await page.keyboard.press("Escape");
  await openRoster(page);
  await expect(dialog.getByRole("checkbox", { name: reviewer.name, exact: true })).toBeChecked();
  await expect(dialog.getByRole("listitem").filter({ hasText: "Answers first" })).toContainText(
    reviewer.name,
  );
});

test("a paired member with view-only agent access can search but cannot change the roster", async ({
  app,
  page,
}) => {
  const { ws, id, lead, reviewer, designer, agents, get } = await setup(app);
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const joined = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Workshop tablet" }),
  });
  const { ok } = (await joined.json()) as { ok: { token: string; device_id: string } };
  const member = caller(app.url, ok.token);
  await app.call("devices.set_agents", {
    id: ok.device_id,
    workspace_id: ws,
    agents: { [lead.id]: "view", [reviewer.id]: "view" },
  });
  expect(await member("people.me", {}, ws)).toMatchObject({ role: "member" });
  expect(await member("conversations.get", { id }, ws)).toMatchObject({ agent_access: "view" });
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + id);
  const dialog = await openRoster(page);
  const search = dialog.getByRole("searchbox", { name: "Search agents", exact: true });
  await search.fill("asha");
  await expect(dialog.getByRole("checkbox", { name: reviewer.name, exact: true })).toBeDisabled();
  await expect(
    dialog.getByRole("button", { name: `Let ${reviewer.name} answer first`, exact: true }),
  ).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Save team", exact: true })).toHaveCount(0);
  await search.fill(designer.name);
  await expect(dialog.getByText("No matching agents", { exact: true })).toBeVisible();
  await expect(
    member("conversations.update", { id, expected_agents: agents, agent_ids: [reviewer.id] }, ws),
  ).rejects.toThrow();
  expect(await get()).toMatchObject({ agent_ids: agents });
});

test("the channel picture survives a settings save, a roster save and reload until explicitly removed", async ({
  app,
  page,
}) => {
  const { ws, id, reviewer } = await setup(app);
  const stored = () => app.call("conversations.channel", { id }, ws) as Promise<ChannelSettings>;
  await app.open(page, "/chat/" + id, ws);
  const settings = page.getByRole("dialog", { name: "Team chat settings", exact: true });
  const openSettings = async () => {
    await button(page, "Discussions").click();
    await button(page, "Team chat settings").click();
  };
  const save = settings.getByRole("button", { name: "Save", exact: true });
  const remove = settings.getByRole("button", { name: "Remove picture", exact: true });
  const picture = settings.locator("img[src^='data:image/png']");
  await openSettings();
  await settings.getByLabel("Team picture").setInputFiles({
    name: "workshop.png",
    mimeType: "image/png",
    buffer: Buffer.from(png(96, 96), "base64"),
  });
  await expect(remove).toBeVisible();
  await expect(picture).toHaveJSProperty("naturalWidth", 96);
  const src = (await picture.getAttribute("src"))!;
  await save.click();
  await expect(settings).toHaveCount(0);
  const saved = (await stored()).picture;
  expect(saved).toHaveLength(96 * 96 * 4 * 2);
  expect(saved).toMatch(/^[0-9a-f]+$/);
  await page.keyboard.press("Escape");

  const dialog = await openRoster(page);
  await dialog.getByRole("button", { name: `Let ${reviewer.name} answer first`, exact: true }).click();
  await dialog.getByRole("button", { name: "Save team", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await page.reload();
  await openSettings();
  await expect(picture).toHaveAttribute("src", src);
  expect((await stored()).picture).toBe(saved);
  await settings.getByLabel("Purpose").fill("Plan the next workshop");
  await save.click();
  await expect(settings).toHaveCount(0);
  expect((await stored()).picture).toBe(saved);
  await page.reload();
  await openSettings();
  await expect(picture).toHaveAttribute("src", src);
  await remove.click();
  await expect(picture).toHaveCount(0);
  expect((await stored()).picture).toBe(saved);
  await save.click();
  await expect(settings).toHaveCount(0);
  expect((await stored()).picture).toBeNull();
  await page.reload();
  await openSettings();
  await expect(picture).toHaveCount(0);
  await expect(remove).toHaveCount(0);
  await expect(settings.getByLabel("Purpose")).toHaveValue("Plan the next workshop");
});

test("the Hindi roster can search and review a removal on a narrow screen", async ({ app, page }) => {
  const { ws, id, lead, reviewer, designer, get } = await setup(app);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/chat/" + id, ws);
  await button(page, "चैट के साधन").click();
  await button(page, "टीम और काम").click();
  const dialog = page.getByRole("dialog", { name: "टीम और काम", exact: true });
  const search = dialog.getByRole("searchbox", { name: "एजेंट खोजें", exact: true });
  await search.fill("दीया");
  await expect(dialog.getByRole("checkbox", { name: designer.name, exact: true })).toBeVisible();
  await search.fill(reviewer.name);
  await dialog.getByRole("checkbox", { name: reviewer.name, exact: true }).uncheck();
  await dialog.getByRole("button", { name: "टीम सहेजें", exact: true }).click();
  const review = page.getByRole("dialog", { name: "इस बातचीत से एजेंट हटाएँ?", exact: true });
  await expect(review.getByRole("listitem")).toHaveText(reviewer.name);
  expect(await review.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  await review.getByRole("button", { name: "हटाएँ और सहेजें", exact: true }).click();
  await expect(review).toHaveCount(0);
  expect(await get()).toMatchObject({ kind: "group", agent_ids: [lead.id] });
});

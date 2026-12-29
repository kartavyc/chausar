import AxeBuilder from "@axe-core/playwright";
import { DatabaseSync } from "node:sqlite";
import type { Agent, Conversation, Workspace } from "../../src/contracts";
import { workspaceName } from "../../src/engine/workspace-name";
import { expect, test } from "./fixtures";

test("sidebar folders fold by keyboard, open the true latest chat, and start a new chat without auto-sending or dropping drafts", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Atelier North");
  const ira = (await app.call(
    "agents.create",
    { name: "Ira", role: "Designer", folder: "Design" },
    ws,
  )) as Agent;
  await app.call("agents.create", { name: "Dev", role: "Copywriter", folder: "Design" }, ws);
  const neena = (await app.call(
    "agents.create",
    { name: "Neena", role: "Planner", folder: "Operations" },
    ws,
  )) as Agent;

  const pinnedOld = (await app.call(
    "conversations.create",
    { title: "Pinned archive", agent_ids: [ira.id] },
    ws,
  )) as Conversation;
  await app.call("conversations.update", { id: pinnedOld.id, pinned: true }, ws);
  const newest = (await app.call(
    "conversations.create",
    { title: "Fresh layout", agent_ids: [ira.id] },
    ws,
  )) as Conversation;
  // Make sure the unpinned chat has a strictly newer timestamp than the pinned one.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const now = Date.now();
    db.prepare("UPDATE conversations SET last_at = ? WHERE id = ?").run(now - 60_000, pinnedOld.id);
    db.prepare("UPDATE conversations SET last_at = ? WHERE id = ?").run(now + 60_000, newest.id);
  } finally {
    db.close();
  }

  await page.setViewportSize({ width: 1280, height: 800 });
  await app.open(page, "/files", ws);

  const nav = page.getByRole("navigation", { name: "Main" });
  const section = nav.getByRole("region", { name: "Your agents" });
  const design = section.getByRole("button", { name: "Design", exact: true });
  const operations = section.getByRole("button", { name: "Operations", exact: true });

  await expect(design).toHaveAttribute("aria-expanded", "true");
  await expect(operations).toHaveAttribute("aria-expanded", "true");
  await expect(section.getByRole("button", { name: "Ira", exact: true })).toBeVisible();
  await expect(section.getByRole("button", { name: "Neena", exact: true })).toBeVisible();
  // Regular destinations stay reachable alongside coworker folders.
  await expect(nav.getByRole("link", { name: "Files", exact: true })).toHaveAttribute("aria-current", "page");
  await expect(nav.getByRole("link", { name: "Connections", exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("desktop-folders.png") });

  // Fold and unfold a folder using the keyboard.
  await design.focus();
  await page.keyboard.press("Enter");
  await expect(design).toHaveAttribute("aria-expanded", "false");
  await expect(section.getByRole("button", { name: "Ira", exact: true })).toHaveCount(0);
  await expect(section.getByRole("button", { name: "Neena", exact: true })).toBeVisible();
  await page.keyboard.press("Space");
  await expect(design).toHaveAttribute("aria-expanded", "true");
  await expect(section.getByRole("button", { name: "Ira", exact: true })).toBeVisible();

  // Clicking an agent opens their newest active chat, not an older pinned chat.
  await section.getByRole("button", { name: "Ira", exact: true }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + newest.id));
  await expect(page.getByRole("heading", { level: 1, name: "Fresh layout" })).toBeVisible();

  // Draft words in /chat/new survive switching target via the sidebar's + action without creating a chat.
  await page.goto(app.url + "/chat/new");
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill("Keep this draft unsent");
  const beforeCount = ((await app.call("conversations.list", {}, ws)) as Conversation[]).length;
  await section.getByRole("button", { name: "New chat with Neena", exact: true }).click();
  await expect(page).toHaveURL(new RegExp("/chat/new\\?with=" + neena.id));
  await expect(page.getByRole("heading", { name: "What should Neena work on?" })).toBeVisible();
  await expect(composer).toHaveValue("");
  await composer.fill("Neena's private outline");
  await page.goBack();
  await expect(page).toHaveURL(app.url + "/chat/new");
  await expect(composer).toHaveValue("Keep this draft unsent");
  await section.getByRole("button", { name: "New chat with Neena", exact: true }).click();
  await expect(composer).toHaveValue("Neena's private outline");
  expect(((await app.call("conversations.list", {}, ws)) as Conversation[]).length).toBe(beforeCount);

  // Keyboard context menu (Shift+F10) opens agent details.
  await section.getByRole("button", { name: "Ira", exact: true }).press("Shift+F10");
  await page.getByRole("menuitem", { name: "Agent details", exact: true }).click();
  await expect(page).toHaveURL(new RegExp("/agents/" + ira.id));
});

test("agent filter finds older chats past the default 200-chat page and links from the sidebar", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Long Archive");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const mira = (await app.call(
    "agents.create",
    { name: "Mira", role: "Support lead", folder: "Support" },
    ws,
  )) as Agent;
  await app.call("agents.create", { name: "Kabir", role: "Account lead", folder: "Sales" }, ws);

  const buried = (await app.call(
    "conversations.create",
    { title: "Mira early ticket", agent_ids: [mira.id] },
    ws,
  )) as Conversation;

  // Insert 205 newer conversations with the lead agent so Mira's chat sits past the default 200-chat page.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 5000; BEGIN");
    const base = Date.now() - 500_000;
    db.prepare("UPDATE conversations SET last_at = ? WHERE id = ?").run(base - 10_000, buried.id);
    const insChat = db.prepare(
      "INSERT INTO conversations(id,workspace_id,title,kind,state,pinned,last_at,origin,created_at,updated_at) VALUES(?,?,?,'direct','open',0,?,'owner',?,?)",
    );
    const insAgent = db.prepare(
      "INSERT INTO conversation_agents(conversation_id,agent_id,position) VALUES(?,?,0)",
    );
    for (let i = 1; i <= 205; i++) {
      const id = `cnv_bulk_${String(i).padStart(3, "0")}`;
      const at = base + i * 1000;
      insChat.run(id, ws, `Daily check ${i}`, at, at, at);
      insAgent.run(id, lead.id);
    }
    db.exec("COMMIT");
  } finally {
    db.close();
  }

  await page.setViewportSize({ width: 1280, height: 800 });
  await app.open(page, "/chat/new", ws);

  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const list = page.getByRole("complementary", { name: "Conversations" });
  await expect(list.getByRole("link", { name: /Daily check 205/ })).toBeVisible();
  await expect(list.getByRole("link", { name: /Mira early ticket/ })).toHaveCount(0);

  // Filter by Mira using the compact agent filter control.
  await list.getByRole("button", { name: "Filter by agent", exact: true }).click();
  await page.getByRole("menuitemcheckbox", { name: "Mira" }).click();
  await expect(list.getByRole("button", { name: "Filtered by Mira" })).toBeVisible();
  await expect(list.getByRole("link", { name: /Mira early ticket/ })).toBeVisible();
  await expect(list.getByRole("link", { name: /Daily check 205/ })).toHaveCount(0);
  await page.screenshot({ path: info.outputPath("filtered-chat-list.png") });

  // Opening a chat keeps the agent filter active until cleared.
  await list.getByRole("link", { name: /Mira early ticket/ }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + buried.id));
  await expect(list.getByRole("button", { name: "Filtered by Mira" })).toBeVisible();

  await list.getByRole("button", { name: "Clear agent filter", exact: true }).click();
  await expect(list.getByRole("button", { name: "Filter by agent", exact: true })).toBeVisible();
  await expect(list.getByRole("link", { name: /Daily check 205/ })).toBeVisible();

  // Sidebar "Show chats" navigates to /chat filtered to Kabir, showing an honest empty state.
  const nav = page.getByRole("navigation", { name: "Main" });
  await nav.getByRole("button", { name: "More for Kabir", exact: true }).click();
  await page.getByRole("menuitem", { name: "Show chats", exact: true }).click();
  await expect(list.getByRole("button", { name: "Filtered by Kabir" })).toBeVisible();
  await expect(list.getByText("No conversations with Kabir")).toBeVisible();
  await expect(list.getByRole("button", { name: "New chat with Kabir" }).first()).toBeVisible();
});

test("narrow screen in Hindi works with collapsible folders, agent filter and clean accessibility", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio Dakshin");
  const asha = (await app.call(
    "agents.create",
    { name: "Asha", role: "Account lead", folder: "बिक्री" },
    ws,
  )) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { title: "Order review", agent_ids: [asha.id] },
    ws,
  )) as Conversation;

  await page.setViewportSize({ width: 375, height: 812 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/", ws);

  // Open mobile navigation drawer from bottom bar.
  await page
    .getByRole("navigation", { name: "मुख्य" })
    .getByRole("button", { name: "और", exact: true })
    .click();
  const drawer = page.getByRole("dialog", { name: "मुख्य" });
  await expect(drawer.getByRole("button", { name: "आपके एजेंट", exact: true })).toBeVisible();
  await expect(drawer.getByRole("button", { name: "बिक्री", exact: true })).toBeVisible();
  await expect(drawer.getByRole("button", { name: "Asha", exact: true })).toBeVisible();
  expect(await drawer.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("narrow-hindi-drawer.png") });

  const drawerScan = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
  expect(
    drawerScan.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
  ).toEqual([]);

  // Tapping Asha closes the drawer and opens her latest chat.
  await drawer.getByRole("button", { name: "Asha", exact: true }).click();
  await expect(drawer).toBeHidden();
  await expect(page).toHaveURL(new RegExp("/chat/" + chat.id));

  // Back to chat list on phone and filter by agent in Hindi.
  await page.goto(app.url + "/chat");
  await page.getByRole("button", { name: "एजेंट के अनुसार छाँटें", exact: true }).click();
  await page.getByRole("menuitemcheckbox", { name: "Asha" }).click();
  await expect(page.getByRole("button", { name: "Asha के अनुसार छँटा" })).toBeVisible();
  await expect(page.getByRole("link", { name: /Order review/ })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("narrow-hindi-filter.png") });
});

test("switching workspaces clears agent folders and chat filter without storing private names", async ({
  app,
  page,
}) => {
  const wsA = await app.workspace("Studio Alpha");
  const wsB = await app.workspace("Studio Beta");
  const zoya = (await app.call(
    "agents.create",
    { name: "Zoya", role: "Counsel", folder: "Private Legal" },
    wsA,
  )) as Agent;
  await app.call("agents.create", { name: "Rohan", role: "Dispatch", folder: "Logistics" }, wsB);

  const spaces = (await app.call("workspaces.list", {})) as Workspace[];
  const betaLabel = workspaceName(
    spaces.find((s) => s.id === wsB)!,
    spaces,
  );

  await app.open(page, `/chat?agent=${encodeURIComponent(zoya.id)}`, wsA);
  const nav = page.getByRole("navigation", { name: "Main" });
  const legal = nav.getByRole("button", { name: "Private Legal", exact: true });
  await expect(legal).toBeVisible();
  await legal.click();
  await expect(legal).toHaveAttribute("aria-expanded", "false");

  // Private folder names, agent names and filter selections never touch browser storage.
  const dumped = await page.evaluate(() => JSON.stringify(localStorage));
  expect(dumped).not.toContain("Private Legal");
  expect(dumped).not.toContain("Zoya");
  expect(dumped).not.toContain(zoya.id);

  // Switch to Studio Beta.
  await nav.getByRole("button", { name: /Workspace: / }).click();
  await page.getByRole("menuitemcheckbox", { name: betaLabel, exact: true }).click();
  await expect(nav.getByRole("button", { name: "Workspace: " + betaLabel, exact: true })).toBeVisible();

  await expect(nav.getByRole("button", { name: "Logistics", exact: true })).toBeVisible();
  await expect(nav.getByRole("button", { name: "Rohan", exact: true })).toBeVisible();
  await expect(nav).not.toContainText("Private Legal");
  await expect(nav).not.toContainText("Zoya");

  await page.goto(app.url + "/chat");
  await expect(page.getByRole("button", { name: "Filtered by Zoya" })).toHaveCount(0);
});

test("a paired viewer reaches allowed chats, never sees new-chat actions, hidden agents or owner drafts", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Shared Desk");
  const tara = (await app.call(
    "agents.create",
    { name: "Tara", role: "Advisor", folder: "Client Care" },
    ws,
  )) as Agent;
  await app.call("agents.create", { name: "Nikhil", role: "Analyst", folder: "Client Care" }, ws);
  const ghost = (await app.call(
    "agents.create",
    { name: "Ghost Agent", role: "Internal", folder: "Client Care" },
    ws,
  )) as Agent;
  await app.call("agents.update", { id: ghost.id, hidden: true }, ws);
  const archived = (await app.call(
    "agents.create",
    { name: "Old Helper", role: "Former", folder: "Client Care" },
    ws,
  )) as Agent;
  await app.call("agents.archive", { id: archived.id }, ws);

  const review = (await app.call(
    "conversations.create",
    { title: "Client review", agent_ids: [tara.id] },
    ws,
  )) as Conversation;

  // Owner writes a private draft on this chat.
  await app.open(page, "/chat/" + review.id, ws);
  await page.locator("textarea[data-message]").last().fill("Owner private memo");

  const viewerPage = await browser.newPage();
  try {
    const pair = (await app.call("devices.pair_start", {
      name: "Read Only",
      role: "viewer",
      workspaces: [ws],
    })) as { code: string };
    const res = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pair.code, name: "Read Only" }),
    });
    const { ok } = (await res.json()) as { ok: { token: string } };
    await viewerPage.goto(app.url + "/#token=" + ok.token);

    const nav = viewerPage.getByRole("navigation", { name: "Main" });
    const section = nav.getByRole("region", { name: "Your agents" });
    await expect(section.getByRole("button", { name: "Tara", exact: true })).toBeVisible();
    await expect(section.getByRole("button", { name: "Nikhil", exact: true })).toBeVisible();
    await expect(section).not.toContainText("Ghost Agent");
    await expect(section).not.toContainText("Old Helper");
    // Viewers cannot start new chats.
    await expect(section.getByRole("button", { name: /New chat with/ })).toHaveCount(0);

    // Clicking Tara opens her latest chat without exposing the owner's draft.
    await section.getByRole("button", { name: "Tara", exact: true }).click();
    await expect(viewerPage).toHaveURL(new RegExp("/chat/" + review.id));
    await expect(viewerPage.locator("body")).not.toContainText("Owner private memo");

    // Clicking Nikhil (no chats yet) opens the empty agent-filtered chat list without a create button.
    await section.getByRole("button", { name: "Nikhil", exact: true }).click();
    await expect(viewerPage.getByText("No conversations with Nikhil")).toBeVisible();
    await expect(viewerPage.getByRole("button", { name: "New chat with Nikhil" })).toHaveCount(0);
  } finally {
    await viewerPage.close();
  }
});

test("looking around works across workspaces and each keeps its own draft", async ({ page, fresh }) => {
  const first = await fresh.workspace("Kaveri Crafts");
  await fresh.workspace("Deccan Press");
  await fresh.open(page, "/", first);
  await page.getByRole("button", { name: "Look around first" }).click();
  const draft = page.getByRole("textbox", { name: "Draft a request" });
  const change = async (name: string) => {
    await page.getByRole("button", { name: /^Workspace: / }).click();
    await page.getByRole("menuitemcheckbox", { name, exact: true }).click();
    await expect(page.getByRole("button", { name: "Workspace: " + name })).toBeVisible();
  };
  await draft.fill("Prepare a winter catalogue");
  await change("Deccan Press");
  await expect(draft).toHaveValue("");
  await draft.fill("Proof the introduction");
  await change("Kaveri Crafts");
  await expect(draft).toHaveValue("Prepare a winter catalogue");
  await change("Deccan Press");
  await expect(draft).toHaveValue("Proof the introduction");
});

test("creating a workspace from a conversation opens its own Home", async ({ page, app }) => {
  const original = await app.workspace("Willow Press");
  const { id } = (await app.call("conversations.create", { title: "Proofs" }, original)) as Conversation;
  await app.open(page, "/chat/" + id, original);
  await expect(page.locator("[data-chat-main] textarea[data-message]")).toBeVisible();
  for (const width of [820, 900]) {
    await page.setViewportSize({ width, height: 760 });
    const column = page.locator("[data-chat-main]");
    const button = page.getByRole("main").getByRole("button", { name: "Conversations", exact: true });
    await expect(button).toBeVisible();
    const bounds = await button.boundingBox();
    const content = await column.locator(":scope > div:last-child").boundingBox();
    expect(bounds!.y + bounds!.height).toBeLessThanOrEqual(content!.y);
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.getByRole("button", { name: /^Workspace: / }).click();
  await page.getByRole("menuitem", { name: "New workspace", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "New workspace" });
  await dialog.getByLabel("Name", { exact: true }).fill("Banyan Books");
  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page.getByRole("button", { name: "Workspace: Banyan Books" })).toBeVisible();
  await expect(page).toHaveURL(app.url + "/");
  await expect(page.getByRole("heading", { name: "What should we start with?" })).toBeVisible();
  await expect(app.call("conversations.get", { id }, original)).resolves.toMatchObject({ id });
});

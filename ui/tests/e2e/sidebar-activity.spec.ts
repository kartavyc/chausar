import AxeBuilder from "@axe-core/playwright";
import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";
import { workspaceName } from "../../src/engine/workspace-name";
import type { Agent, Conversation, Run, Task, Workspace } from "../../src/contracts";

test("sidebar sections fold independently with a keyboard and keep pinned and active links visible", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Workshop");
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, "/files", ws);
  const bar = page.getByRole("navigation", { name: "Main" });
  const run = bar.getByRole("button", { name: "Run", exact: true });
  const setup = bar.getByRole("button", { name: "Set up", exact: true });
  await expect(bar.getByRole("link", { name: "Connections" })).toBeInViewport({ ratio: 1 });
  await page.screenshot({ path: info.outputPath("short.png") });
  await bar.getByRole("link", { name: "Dashboards" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Keep in sidebar" }).click();
  await run.focus();
  await page.keyboard.press("Enter");
  await expect(run).toHaveAttribute("aria-expanded", "false");
  await expect(bar.getByRole("link", { name: "Files" })).toHaveAttribute("aria-current", "page");
  await expect(bar.getByRole("link", { name: "Content" })).toHaveCount(0);
  await setup.click();
  await page.reload();
  await expect(setup).toHaveAttribute("aria-expanded", "false");
  await expect(run).toHaveAttribute("aria-expanded", "false");
  const pinned = bar.getByRole("link", { name: "Dashboards" });
  await expect(pinned).toBeVisible();
  await page.screenshot({ path: info.outputPath("folded.png") });
  await pinned.click({ button: "right" });
  await page.getByRole("menuitem", { name: "Unpin" }).click();
  await expect(pinned).toHaveCount(0);
  await bar.getByRole("button", { name: "More in Run" }).click();
  await page.getByRole("menuitem", { name: "Content", exact: true }).click();
  await expect(bar.getByRole("link", { name: "Content" })).toHaveAttribute("aria-current", "page");
  await expect(bar.getByRole("link", { name: "Files" })).toHaveCount(0);
  await bar.getByRole("button", { name: "More in Set up" }).click();
  await page.getByRole("menuitem", { name: "Agents", exact: true }).click();
  await expect(bar.getByRole("link", { name: "Agents" })).toBeVisible();
  await run.click();
  await expect(bar.getByRole("link", { name: "Files" })).toBeVisible();
  await expect(setup).toHaveAttribute("aria-expanded", "false");
});

test("active helpers and pinned drafts can be reopened from another page without exposing private words", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Editorial studio");
  const other = await app.workspace("Neighbouring workspace");
  await app.call("conversations.create", { title: "Other business notebook" }, other);
  const brief = (await app.call("conversations.create", { title: "Spring brief" }, ws)) as Conversation;
  await app.call("conversations.update", { id: brief.id, pinned: true }, ws);
  const designer = (await app.call("agents.create", { name: "Saira", role: "Designer" }, ws)) as Agent;
  await app.call("agents.create", { name: "Dev", role: "Writer" }, ws);
  await app.call("agents.create", { name: "Neena", role: "Planner" }, ws);
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, "/chat/" + brief.id, ws);
  const draft = page.getByRole("textbox", { name: /Message/ }).last();
  await draft.fill("Keep these edits to myself");
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Home" }).click();
  const lead = (await app.call("conversations.create", { title: "Launch notes" }, ws)) as Conversation;
  app.ai.turns.push(
    {
      when: "Introduce the collection",
      steps: [
        () => ({ tool: { name: "tasks.delegate", input: { agent: "Saira", title: "Choose the colours" } } }),
        () => ({
          tool: { name: "tasks.delegate", input: { agent: "Dev", title: "Write the announcement" } },
        }),
        () => ({ tool: { name: "tasks.delegate", input: { agent: "Neena", title: "Plan the opening" } } }),
        () => ({ text: "Sent for review." }),
      ],
    },
    {
      when: "Choose the colours",
      steps: [() => ({ text: "Warm afternoon tones. ".repeat(400), slow: true })],
    },
    { when: "Plan the opening", steps: [() => ({ text: "Visit the studio. ".repeat(490), slow: true })] },
    { when: "Write the announcement", steps: [() => ({ text: "New collection. ".repeat(500), slow: true })] },
  );
  await app.call("messages.send", { conversation_id: lead.id, text: "Introduce the collection" }, ws);
  const runs = async () => (await app.call("runs.list", { open: true }, ws)) as Run[];
  await expect
    .poll(async () => (await runs()).filter((r) => r.state === "working" && r.parent_run_id).length)
    .toBe(3);
  const button = page.getByRole("button", { name: /Quick switch/ });
  await expect(button).toContainText("Agents at work");
  await expect(button).toHaveAccessibleName("Agents at work · Quick switch");
  const scan = await new AxeBuilder({ page })
    .include('button[aria-label*="Quick switch"]')
    .withRules(["label-content-name-mismatch"])
    .analyze();
  expect(scan.violations).toEqual([]);
  await expect(page.getByRole("main").getByRole("heading", { name: "Working now" })).toBeVisible();
  // Today shows the newest conversation. Pinned drafts stay in Quick switch.
  const recent = page.getByRole("region", { name: "Recent chats" });
  await expect(recent.getByRole("link", { name: /Launch notes/ })).toBeVisible();
  await expect(recent).not.toContainText("Keep these edits");
  await page.screenshot({ path: info.outputPath("home.png") });
  const bar = page.getByRole("separator", { name: "Sidebar width" });
  await bar.focus();
  for (let i = 0; i < 6; i++) await page.keyboard.press("ArrowLeft");
  await expect(
    button
      .locator("span")
      .filter({ hasText: /^Agents at work$/ })
      .last(),
  ).toBeVisible();
  expect(
    await button
      .locator("span")
      .filter({ hasText: /^Agents at work$/ })
      .last()
      .evaluate((e) => e.scrollWidth <= e.clientWidth),
  ).toBe(true);
  await button.focus();
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Agents and chats" });
  await expect(dialog.getByRole("link", { name: /Saira.*Choose the colours/ })).toBeVisible();
  await expect(dialog.getByRole("link", { name: /Dev.*Write the announcement/ })).toBeVisible();
  await expect(dialog.getByRole("link", { name: /Spring brief/ })).toContainText("Draft");
  await expect(dialog).not.toContainText("Keep these edits");
  await expect(dialog).not.toContainText("Other business notebook");
  await page.screenshot({ path: info.outputPath("activity.png") });
  await page.keyboard.press("Escape");
  await expect(button).toBeFocused();
  await page.keyboard.press("ControlOrMeta+b");
  await button.click();
  const helper = (await runs()).find((r) => r.agent_id === designer.id)!;
  await dialog.getByRole("link", { name: /Saira.*Choose the colours/ }).click();
  await expect(page).toHaveURL(new RegExp("/chat/" + helper.conversation_id));
  await button.click();
  await dialog.getByRole("link", { name: /Spring brief/ }).click();
  await expect(draft).toHaveValue("Keep these edits to myself");
  for (const job of (await runs()).filter((r) => !r.parent_run_id))
    await app.call("runs.stop", { id: job.id }, ws);
});

test("new chats only start with the selected agent and the switcher works on a phone", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Art studio");
  const agent = (await app.call("agents.create", { name: "Amal", role: "Editor" }, ws)) as Agent;
  const chat = (await app.call("conversations.create", { title: "Project calendar" }, ws)) as Conversation;
  await app.call("conversations.pause", { id: chat.id }, ws);
  await app.call("messages.send", { conversation_id: chat.id, text: "Hold these details" }, ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/", ws);
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("button", { name: "More", exact: true })
    .click();
  await page.getByRole("button", { name: /Quick switch/ }).click();
  const dialog = page.getByRole("dialog", { name: "Agents and chats" });
  await expect(dialog.getByRole("link", { name: /Project calendar/ })).toContainText("Paused");
  await expect(dialog).not.toContainText("Working");
  await expect(dialog).not.toContainText("Hold these details");
  await page.screenshot({ path: info.outputPath("phone.png") });
  await dialog.getByRole("link", { name: "Amal" }).click();
  await expect(page).toHaveURL(new RegExp("/chat/new\\?with=" + agent.id));
  await expect(page.getByRole("heading", { name: "What should Amal work on?" })).toBeVisible();
  expect((await app.call("conversations.list", {}, ws)) as Conversation[]).toHaveLength(1);
});

test("quick switch by keyboard keeps recent work alongside many pins and clears it when switching workspaces", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Client files");
  // Two studios can have the same display name. Choose the one that owns the supplier chat.
  await app.workspace("Separate studio");
  const other = await app.workspace("Separate studio");
  const spaces = (await app.call("workspaces.list", {})) as Workspace[];
  const label = workspaceName(
    spaces.find((space) => space.id === other)!,
    spaces,
  );
  expect(label).not.toBe("Separate studio");
  await app.call("conversations.create", { title: "Supplier calendar" }, other);
  const long =
    "Quarterly placement calendar with interview availability, locations and scheduling for multiple candidates";
  const archive = (await app.call(
    "agents.create",
    { name: "No longer in roster", role: "Assistant" },
    ws,
  )) as Agent;
  await app.call("agents.update", { id: archive.id, hidden: true }, ws);
  for (let n = 1; n <= 25; n++) {
    const c = (await app.call("conversations.create", { title: n + " " + long }, ws)) as Conversation;
    await app.call("conversations.update", { id: c.id, pinned: true }, ws);
  }
  await app.call("conversations.create", { title: "Today’s calls" }, ws);
  await app.open(page, "/", ws);
  await expect(page.getByRole("main").getByRole("link", { name: /Today’s calls/ })).toBeVisible();
  const trigger = page.getByRole("button", { name: "Quick switch", exact: true });
  await expect(trigger).toBeVisible();
  await page.keyboard.press("ControlOrMeta+Shift+p");
  await page.getByRole("combobox").fill(">quick switch");
  await expect(page.getByRole("option", { name: "Quick switch" })).toHaveAttribute("aria-selected", "true");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Agents and chats" });
  await expect(dialog.getByRole("link", { name: /Today’s calls/ })).toBeVisible();
  await expect(dialog.getByRole("link", { name: /Quarterly placement/ })).toHaveCount(4);
  await expect(dialog).not.toContainText("No longer in roster");
  await expect(dialog).not.toContainText("Supplier calendar");
  await page.screenshot({ path: info.outputPath("many.png") });
  await dialog.getByRole("button", { name: "Show more" }).click();
  await expect(dialog.getByRole("link", { name: /Quarterly placement/ })).toHaveCount(25);
  await expect(dialog.getByRole("link", { name: /Today’s calls/ })).toBeVisible();
  await expect(dialog.getByRole("link", { name: /1 Quarterly placement/ }).first()).toContainText(long);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: /Workspace: / }).click();
  await page.getByRole("menuitemcheckbox", { name: label, exact: true }).click();
  await expect(page.getByRole("button", { name: "Workspace: " + label, exact: true })).toBeVisible();
  await trigger.click();
  await expect(dialog.getByRole("link", { name: /Supplier calendar/ })).toBeVisible();
  await expect(dialog).not.toContainText("Quarterly placement");
  await expect(dialog).not.toContainText("Today’s calls");
});

test("a paired reader can reopen allowed work without seeing drafts or restricted work", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Shared room");
  const chat = (await app.call("conversations.create", { title: "Planning notes" }, ws)) as Conversation;
  const restricted = (await app.call("agents.create", { name: "Restricted editor" }, ws)) as Agent;
  const privateChat = (await app.call(
    "conversations.create",
    { title: "Restricted notebook", agent_ids: [restricted.id] },
    ws,
  )) as Conversation;
  const prerequisite = (await app.call("tasks.create", { title: "Collect a sample" }, ws)) as Task;
  await app.call(
    "tasks.create",
    {
      title: "Restricted background task",
      agent_id: restricted.id,
      about: { type: "conversation", id: privateChat.id },
      depends_on: [prerequisite.id],
    },
    ws,
  );
  await app.open(page, "/chat/" + chat.id, ws);
  await page
    .getByRole("textbox", { name: /Message/ })
    .last()
    .fill("Internal working notes");
  const panel = await browser.newPage();
  try {
    const pair = (await app.call("devices.pair_start", {
      name: "Observer",
      role: "viewer",
      workspaces: [ws],
    })) as { code: string };
    const res = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pair.code, name: "Observer" }),
    });
    const { ok } = (await res.json()) as { ok: { token: string; device_id: string } };
    await app.call(
      "devices.set_agents",
      { id: ok.device_id, workspace_id: ws, agents: { [chat.agent_ids[0]!]: "view" } },
      ws,
    );
    await panel.goto(app.url + "/#token=" + ok.token);
    await panel.getByRole("button", { name: /Quick switch/ }).click();
    const dialog = panel.getByRole("dialog", { name: "Agents and chats" });
    const notes = dialog.getByRole("link", { name: /Planning notes/ });
    await expect(notes).toBeVisible();
    await expect(
      dialog.locator("[aria-busy=false]").getByRole("link", { name: /Planning notes/ }),
    ).toBeVisible();
    await expect(dialog).not.toContainText("Draft");
    await expect(dialog).not.toContainText("Internal working notes");
    await expect(dialog).not.toContainText("Restricted");
    await expect(dialog.getByRole("heading", { name: "Start a chat with" })).toHaveCount(0);
    await notes.click();
    await expect(panel).toHaveURL(new RegExp("/chat/" + chat.id));
  } finally {
    await panel.close();
  }
});

test("a blocked assignment stays reachable without showing the agent as working", async ({ app, page }) => {
  const ws = await app.workspace("Reading room");
  const chat = (await app.call("conversations.create", { title: "Follow up" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: "Check the printed proposal" }, ws);
  const recent = async () => ((await app.call("runs.list", { conversation_id: chat.id }, ws)) as Run[])[0];
  await expect.poll(async () => (await recent())?.state).toBe("done");
  const id = (await recent())!.id;
  // Simulate a provider interruption in this throwaway workspace only.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare("UPDATE runs SET state='blocked', ended_at=NULL WHERE id=?").run(id);
  } finally {
    db.close();
  }
  await app.open(page, "/files", ws);
  const trigger = page.getByRole("button", { name: /Quick switch/ });
  await expect(trigger).toContainText("Open assignments");
  await trigger.click();
  const dialog = page.getByRole("dialog", { name: "Agents and chats" });
  await expect(dialog).not.toContainText("Working");
  const row = dialog.getByRole("link", { name: /Check the printed proposal/ });
  await expect(row).toContainText("Needs your help");
  await row.click();
  await expect(page).toHaveURL(new RegExp("/chat/" + chat.id));
});

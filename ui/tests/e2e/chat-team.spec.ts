import { DatabaseSync } from "node:sqlite";
import { expect, test } from "./fixtures";
import { parallelTest } from "./parallel-team";
import type { Conversation, Task } from "../../src/contracts";

test("create a team, change the first responder and restore the chat", async ({ page, app }, info) => {
  const ws = await app.workspace("Studio team");
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id: asha } = (await app.call("agents.create", { name: "Asha Rao" }, ws)) as { id: string };
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "New team chat" }).click();
  const dialog = page.getByRole("dialog");
  const create = dialog.getByRole("button", { name: "Create team chat" });
  await expect(create).toBeDisabled();
  await dialog.getByLabel("Chat name").fill("Studio planning");
  await expect(create).toBeEnabled();
  await dialog.getByRole("checkbox", { name: "Asha Rao" }).check();
  await create.click();
  const team = page.getByRole("button", { name: "Team and tasks" });
  await team.click();
  await dialog.getByRole("button", { name: "Let Asha Rao answer first" }).click();
  await page.screenshot({ path: info.outputPath("team.png") });
  await dialog.getByRole("button", { name: "Save team" }).click();
  await expect(dialog).toHaveCount(0);
  const [c] = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(c?.agent_ids).toEqual([asha, lead]);
  expect(c?.kind).toBe("group");
  const menu = page.getByRole("button", { name: "More for this conversation" });
  await menu.click();
  await page.getByRole("menuitem", { name: "Archive", exact: true }).click();
  await expect(page.getByText("This conversation is archived.")).toBeVisible();
  await team.click();
  await expect(dialog.getByRole("button", { name: "Close", exact: true })).toBeFocused();
  await expect(dialog.getByRole("button", { name: "New task" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Open it again" }).click();
  await expect(page.getByText("This conversation is archived.")).toHaveCount(0);
  await page.reload();
  await team.click();
  await expect(dialog.getByRole("checkbox", { name: "Asha Rao" })).toBeChecked();
  await dialog.getByRole("checkbox", { name: "Chausar" }).uncheck();
  await dialog.getByRole("button", { name: "Save team" }).click();
  const removal = page.getByRole("dialog", { name: "Remove agents from this chat?", exact: true });
  await expect(removal.getByRole("listitem")).toHaveText("Chausar");
  await removal.getByRole("button", { name: "Remove and save", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(async () => ((await app.call("conversations.get", { id: c?.id }, ws)) as Conversation).agent_ids)
    .toEqual([asha]);
});

test("delegate from a team chat and start a real replacement attempt when reassigned", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Delegate team");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  db.exec("PRAGMA busy_timeout = 5000");
  db.prepare("INSERT INTO holds(workspace_id, why, since) VALUES(?, ?, ?)").run(ws, "put_back", Date.now());
  db.close();
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id: asha } = (await app.call("agents.create", { name: "Asha Rao" }, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Briefs", agent_ids: [lead, asha] },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + id, ws);
  const team = page.getByRole("button", { name: "Team and tasks" });
  await team.click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "New task" }).click();
  await dialog.getByLabel("What needs doing").fill("Prepare a quote");
  await dialog.getByRole("combobox", { name: "Who" }).click();
  await page.getByRole("option", { name: "Nobody yet" }).click();
  await dialog.getByRole("button", { name: "Add", exact: true }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const who = panel.getByRole("combobox", { name: "Who" });
  await who.click();
  await page.getByRole("option", { name: "Asha Rao" }).click();
  const task = async () =>
    ((await app.call("tasks.list", { about: { type: "conversation", id } }, ws)) as Task[])[0];
  await expect.poll(async () => (await task())?.agent_id).toBe(asha);
  const first = await task();
  expect(first?.run_id).toBeTruthy();
  await panel.getByRole("link", { name: "Back to team chat" }).click();
  await team.click();
  await dialog.getByRole("button", { name: "Prepare a quote" }).click();
  await expect(who).toContainText("Asha Rao");
  await who.click();
  await page.getByRole("option", { name: "Chausar" }).click();
  const review = page.getByRole("dialog", { name: "Change who does this task" });
  await expect(review).toContainText("Prepare a quote");
  await expect(review).toContainText("Asha Rao");
  expect((await task())?.agent_id).toBe(asha);
  await review.getByRole("button", { name: "Cancel" }).click();
  await expect(review).toHaveCount(0);
  expect((await task())?.run_id).toBe(first?.run_id);
  expect(await app.call("runs.get", { id: first?.run_id }, ws)).toMatchObject({ state: "queued" });
  await who.click();
  await page.getByRole("option", { name: "Chausar" }).click();
  await review.getByRole("button", { name: "Stop and reassign" }).click();
  await expect.poll(async () => (await task())?.agent_id).toBe(lead);
  const replacement = await task();
  expect(replacement?.run_id).toBeTruthy();
  expect(replacement?.run_id).not.toBe(first?.run_id);
  expect(await app.call("runs.get", { id: first?.run_id }, ws)).toMatchObject({ state: "stopped" });
  expect(await app.call("runs.get", { id: replacement?.run_id }, ws)).toMatchObject({
    state: "queued",
    agent_id: lead,
  });
});

test("stop one queued agent, then archive the team and stop the remaining work", async ({ page, app }) => {
  const ws = await app.workspace("Parallel team");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  db.exec("PRAGMA busy_timeout = 5000");
  db.prepare("INSERT INTO holds(workspace_id, why, since) VALUES(?, ?, ?)").run(ws, "put_back", Date.now());
  db.close();
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id: asha } = (await app.call("agents.create", { name: "Asha Rao" }, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Parallel", agent_ids: [lead, asha] },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await box.fill("@Asha Rao and @everyone draft an outline");
  await box.press("Enter");
  await page.getByRole("button", { name: "Team and tasks" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Stop Asha Rao" }).click();
  await expect(dialog.getByRole("button", { name: "Stop Asha Rao" })).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Stop Chausar" })).toBeVisible();
  const c = (await app.call("conversations.get", { id }, ws)) as Conversation;
  expect(c.active.map((a) => a.agent_id)).toEqual([lead]);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Archive and stop current replies" }).click();
  await expect(page.getByText("This conversation is archived.")).toBeVisible();
  expect(await app.call("runs.get", { id: c.active[0]?.id }, ws)).toMatchObject({ state: "stopped" });
});

test("queued messages keep their recipients until delivered or removed", async ({ page, app }) => {
  const ws = await app.workspace("Paused team");
  const { id } = (await app.call("conversations.create", { title: "Proposals" }, ws)) as Conversation;
  await app.call("conversations.pause", { id }, ws);
  await app.call("messages.send", { conversation_id: id, text: "Check the outline" }, ws);
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "Team and tasks" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("checkbox", { name: "Chausar" })).toBeDisabled();
  await expect(dialog.getByText(/Clear or deliver queued/)).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(page.getByRole("region", { name: "Waiting in line" })).toHaveCount(0);
});

parallelTest(
  "stop one working agent and let its teammate finish in the same group",
  async ({ page, team }) => {
    const { chat, runs, history, first, second } = team;
    await page.getByRole("button", { name: "Team and tasks" }).click();
    const dialog = page.getByRole("dialog");
    const stopFirst = dialog.getByRole("button", { name: "Stop " + first.agent.name });
    const stopSecond = dialog.getByRole("button", { name: "Stop " + second.agent.name });
    await expect(stopSecond).toBeVisible();
    await stopFirst.click();
    await expect(stopFirst).toHaveCount(0);
    await expect(stopSecond).toBeVisible();
    await expect.poll(first.agent.closed).toBe(true);
    expect(second.agent.closed()).toBe(false);
    expect((await chat()).active).toEqual([second.run]);
    await page.keyboard.press("Escape");

    const stopped = async () => (await history()).filter((m) => m.run_id === first.run.id);
    await expect.poll(async () => (await stopped())[0]?.state).toBe("stopped");
    const before = await stopped();
    first.agent.finish();
    second.agent.finish();
    await expect.poll(async () => (await chat()).active).toEqual([]);
    await expect(second.article).toContainText(second.agent.name + " finished the outline.");
    const late = page.getByText(first.agent.name + " finished the outline.", { exact: false });
    await expect(late).toHaveCount(0);
    await page.reload();
    await expect(second.article).toContainText(second.agent.name + " finished the outline.");
    await expect(first.article.last()).toContainText(first.agent.name + " started the outline.");
    await expect(late).toHaveCount(0);
    expect(await stopped()).toEqual(before);
    expect((await history()).filter((m) => m.run_id === second.run.id)).toMatchObject([
      { sender: { kind: "agent" }, state: "complete" },
      { sender: { kind: "owner" }, state: "complete" },
    ]);
    expect((await runs()).map((r) => [r.id, r.state, r.turn])).toEqual([
      [second.run.id, "done", second.run.turn],
      [first.run.id, "stopped", first.run.turn],
    ]);
    expect(first.agent.requests).toHaveLength(1);
    expect(second.agent.requests).toHaveLength(1);
  },
);

test("Escape works as soon as an archived team gives focus to Close", async ({ app, page }) => {
  const ws = await app.workspace("Archived team");
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Archived planning", kind: "group", agent_ids: [lead] },
    ws,
  )) as Conversation;
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Archive", exact: true }).click();
  await expect(page.getByText("This conversation is archived.")).toBeVisible();
  const team = page.getByRole("button", { name: "Team and tasks" });
  await page.evaluate(() => {
    function onFocus(event: FocusEvent) {
      const button = event.target;
      if (
        !(button instanceof HTMLButtonElement) ||
        !button.closest('[role="dialog"]') ||
        button.getAttribute("aria-label") !== "Close"
      )
        return;
      document.removeEventListener("focusin", onFocus, true);
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    }
    document.addEventListener("focusin", onFocus, true);
  });
  await team.click();
  await expect(team).toBeFocused();
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

import { randomUUID } from "node:crypto";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("Slack channel guidance follows the channel while only followers change bots", async ({ app, page }) => {
  const ws = await app.workspace("Channel routing");
  const create = (name: string) => app.call("agents.create", { name }, ws) as Promise<{ id: string }>;
  const workshop = await create("Workshop");
  const studio = await create("Studio");
  const connection = randomUUID();
  const follower = randomUUID();
  const sibling = randomUUID();
  const pinned = randomUUID();
  // Synthetic inbox rows only. No sign-in, polling job or provider access.
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout=4000");
    db.prepare(
      `INSERT INTO connections(id,workspace_id,connector,label,method,state,scopes,config,account,created_at,updated_at)
       VALUES(?,?,'slack','Workshop team','none','ready','[]','{}',?,0,0)`,
    ).run(connection, ws, JSON.stringify({ id: "T1:U9", name: "Workshop team" }));
    const add = db.prepare(
      `INSERT INTO inbox_threads(id,workspace_id,channel,connection_id,external_thread,group_chat,state,last_message_at,unread,created_at,updated_at)
       VALUES(?,?,'slack',?,?,1,'open',0,0,0,0)`,
    );
    add.run(follower, ws, connection, "C1:100");
    add.run(sibling, ws, connection, "C1:200");
    add.run(pinned, ws, connection, "C10:300");
  } finally {
    db.close();
  }
  const view = (id: string) => app.call("inbox.thread", { id }, ws) as Promise<ThreadView>;
  const dialog = page.getByRole("dialog", { name: "Slack channel settings" });
  const settings = page.getByRole("button", { name: "Slack channel settings" });
  const review = page.getByRole("switch", { name: /Prepare Slack replies for review/ });
  const guidance = dialog.getByRole("textbox", { name: /Channel guidance/ });
  const choose = async (name: string, option: string) => {
    await dialog.getByRole("combobox", { name, exact: true }).click();
    await page.getByRole("option", { name: option, exact: true }).click();
  };
  const save = async () => {
    await dialog.getByRole("button", { name: "Save", exact: true }).click();
    await expect(dialog).toBeHidden();
  };
  const account = "Default bot for this Slack account";
  await app.open(page, "/inbox?t=" + follower, ws);
  await page.getByRole("button", { name: "Conversation details" }).click();
  // This fixture has a known workspace but no connected Slack login. Old channel rows
  // still open, but they must not offer to share new notes with a replacement account.
  await page.getByRole("button", { name: "Shared business notes", exact: true }).click();
  const notes = page.getByRole("dialog", { name: "Shared business notes" });
  await expect(notes).toContainText("Sharing is paused.");
  await expect(notes.getByRole("button", { name: "Add business note" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(notes).toBeHidden();
  await settings.click();
  await choose(account, "Workshop");
  await choose("Listen to", "Mentions only");
  await guidance.fill("  Use workshop hours  ");
  await save();
  await expect(page.getByText("Account default (Workshop)", { exact: true })).toBeVisible();
  await review.click();
  await expect(review).toBeChecked();

  await page.goto(app.url + "/inbox?t=" + pinned);
  await page.getByRole("button", { name: "Conversation details" }).click();
  await settings.click();
  await expect(guidance).toHaveValue("");
  await choose("Bot for this channel", "Workshop");
  await choose(account, "Studio");
  await guidance.fill("Include sizing");
  await save();
  await expect(page.getByText("Channel bot (Workshop)", { exact: true })).toBeVisible();
  expect((await view(pinned)).thread.assigned_agent).toBe(workshop.id);
  for (const id of [follower, sibling]) {
    expect(await view(id)).toMatchObject({
      thread: { assigned_agent: studio.id },
      slack_review: false,
      slack_channel: {
        default_agent_id: studio.id,
        policy: { agent_id: null, listen: "mentions", guidance: "Use workshop hours" },
      },
    });
  }

  await page.goto(app.url + "/inbox?t=" + sibling);
  await page.getByRole("button", { name: "Conversation details" }).click();
  await settings.click();
  await expect(guidance).toHaveValue("Use workshop hours");
  await choose(account, "No default bot");
  await expect(dialog.getByRole("status")).toContainText("Listening pauses");
  await save();
  await expect(page.getByText("No default bot", { exact: true })).toBeVisible();
  await expect(review).toHaveCount(0);
  await settings.click();
  await choose(account, "Studio");
  await guidance.clear();
  await save();
  await expect(page.getByText("Account default (Studio)", { exact: true })).toBeVisible();
  expect((await view(follower)).slack_channel?.policy).toMatchObject({ guidance: "", listen: "mentions" });
  expect((await view(pinned)).slack_channel?.policy).toMatchObject({
    agent_id: workshop.id,
    guidance: "Include sizing",
  });
});

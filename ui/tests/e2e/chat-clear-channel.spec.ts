import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Agent, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("the owner reviews the main channel before clearing and can see provider copies that remain", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Fixture studio");
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as Agent;
  const { id: mira } = (await app.call("agents.create", { name: "Mira" }, ws)) as Agent;
  const { id: ajay } = (await app.call("agents.create", { name: "Ajay" }, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    { title: "Ceramics channel", agent_ids: [lead, mira] },
    ws,
  )) as Conversation;
  const { id: discussion } = (await app.call(
    "conversations.discuss",
    { channel_id: id, title: "Kiln discussion" },
    ws,
  )) as Conversation;
  const old = "Clay colours for the main meeting";
  const elsewhere = "Kiln booking for the discussion";
  for (const [room, text] of [
    [id, old],
    [discussion, elsewhere],
  ] as const) {
    const input = { conversation_id: room };
    await app.call("messages.send", { ...input, text }, ws);
    await expect.poll(() => app.call("runs.list", input, ws)).toMatchObject([{ state: "done" }]);
  }
  await app.call("files.write", { path: "sample.txt", text: "A file to keep" }, ws);
  await app.open(page, "/chat/" + id, ws);
  const text = (value: string) => page.getByRole("article").filter({ hasText: value }).first();
  await expect(text(old)).toBeVisible();
  const draft = page.locator("[data-chat-main] textarea[data-message]");
  await draft.fill("Unsaved clay draft");
  const openClear = async () => {
    await page.getByRole("button", { name: "More for this conversation" }).click();
    await page.getByRole("menuitem", { name: "Clear channel history", exact: true }).click();
  };
  const dialog = page.getByRole("dialog");
  const clear = dialog.getByRole("button", { name: "Clear channel history", exact: true });
  await openClear();
  await expect(dialog).toContainText("Ceramics channel");
  await expect(dialog).toContainText("Mira");
  await dialog.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(text(old)).toBeVisible();

  await openClear();
  await expect(dialog).toContainText("Mira");
  await app.call("conversations.update", { id, agent_ids: [lead, ajay] }, ws);
  await clear.click();
  await expect(dialog.getByRole("alert")).toContainText("Review it before clearing.");
  await expect(clear).toBeDisabled();
  await expect(text(old)).toHaveCount(1);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    // A provider with no configured runtime cannot delete a copy or contact an account.
    db.prepare(
      "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at) VALUES(?,?,?,?,0,'{}',?)",
    ).run(id, lead, "fixture-history", "fixture-session-canary", Date.now());
  } finally {
    db.close();
  }
  await dialog.getByRole("button", { name: "Review again", exact: true }).click();
  await expect(dialog).toContainText("Ajay");
  await clear.click();
  await expect(dialog.getByRole("heading", { name: "Channel history cleared" })).toBeVisible();
  await expect(dialog).toContainText("Provider may still have a copy");
  await expect(dialog).not.toContainText("fixture-session-canary");
  await dialog.getByRole("button", { name: "Done", exact: true }).click();
  await expect(text(old)).toHaveCount(0);
  await expect(draft).toHaveValue("Unsaved clay draft");
  expect(await app.call("conversations.get", { id }, ws)).toMatchObject({
    title: "Ceramics channel",
    agent_ids: [lead, ajay],
  });
  expect(JSON.stringify(await app.call("messages.list", { conversation_id: discussion }, ws))).toContain(
    elsewhere,
  );
  expect(JSON.stringify(await app.call("files.list", {}, ws))).toContain("sample.txt");
});

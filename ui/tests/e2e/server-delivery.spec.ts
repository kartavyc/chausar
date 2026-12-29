import type { Conversation, QueuedMessage } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("a server can queue the next chat message across workspaces without rewriting the agent", async ({
  app,
  page,
}) => {
  const shop = await app.workspace("Sample shop");
  const studio = await app.workspace("Sample studio");
  const read = () => app.call("messages.delivery_default", {}, studio);
  const { id } = (await app.call("conversations.create", { title: "Supplies" }, studio)) as Conversation;
  const input = { conversation_id: id };
  await app.open(page, "/settings/servers", shop);
  const option = page.getByRole("switch", { name: /Let agents read new messages right away/ });
  await expect(option).toBeChecked();
  await option.click();
  await expect.poll(read).toMatchObject({ join: false });
  await expect(option).not.toBeChecked();
  await app.kill();
  await app.restart();
  expect(await read()).toMatchObject({ join: false });
  await app.open(page, "/chat/" + id, studio);
  await app.call("messages.send", { ...input, text: "Make a long list of supplies" }, studio);
  await expect(page.getByRole("article", { name: "Chausar said" }).first()).toContainText(
    "Line 1 of the list",
  );
  const box = page.locator("textarea[data-message]").last();
  const followUp = "Check the stock after that.";
  await box.fill(followUp);
  await expect(page.getByRole("button", { name: "After this", exact: true })).toBeVisible();
  await box.press("Enter");
  await expect
    .poll(async () =>
      ((await app.call("messages.queue", input, studio)) as QueuedMessage[]).map((m) => [m.text, m.reason]),
    )
    .toEqual([[followUp, "You asked for it to wait."]]);
  await app.call("runs.stop", input, studio);
});

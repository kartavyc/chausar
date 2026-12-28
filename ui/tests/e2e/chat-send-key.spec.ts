import type { Conversation, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("the send key follows the saved device setting across chat windows and a reload", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Keyboard desk");
  const chat = (await app.call("conversations.create", { title: "Agenda" }, ws)) as Conversation;
  const sent = async () => {
    const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
    // The history API returns the latest message first.
    return messages
      .filter((m) => m.sender.kind === "owner")
      .reverse()
      .map((m) => m.parts);
  };
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await expect(box).toBeVisible();
  const settings = await page.context().newPage();
  await app.open(settings, "/settings/this-device", ws);
  const send = settings.getByRole("switch", { name: /Enter sends the message/ });
  await expect(send).toBeChecked();
  await send.press("Space");
  await expect(send).not.toBeChecked();
  await settings.reload();
  await expect(send).not.toBeChecked();
  await box.fill("First item");
  await box.press("Enter");
  await expect(box).toHaveValue("First item\n");
  await box.pressSequentially("Second item");
  expect(await sent()).toEqual([]);
  await box.press("Control+Enter");
  const first = [{ type: "text", text: "First item\nSecond item" }];
  await expect.poll(sent).toEqual([first]);
  await send.press("Space");
  await expect(send).toBeChecked();
  await settings.close();
  await box.fill("Final item");
  await box.press("Shift+Enter");
  await expect(box).toHaveValue("Final item\n");
  await box.pressSequentially("Details");
  await box.press("Enter");
  await expect.poll(sent).toEqual([first, [{ type: "text", text: "Final item\nDetails" }]]);
});

import type { Agent, ChannelSettings, Conversation } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, test } from "./fixtures";

test("a viewer sets one private alert choice for a team and its discussions", async ({ app, page }) => {
  const ws = await app.workspace("Print studio");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const { id } = (await app.call(
    "conversations.create",
    {
      title: "Signs",
      kind: "group",
      agent_ids: [lead.id],
    },
    ws,
  )) as Conversation;
  const child = (await app.call(
    "conversations.discuss",
    { channel_id: id, title: "Assembly" },
    ws,
  )) as Conversation;
  const current = (await app.call("conversations.channel", { id }, ws)) as ChannelSettings;
  await app.call("conversations.set_channel", { ...current, quiet: true }, ws);
  const read = "conversations.channel_alerts";
  const owner = await app.call(read, { id }, ws);
  const reader = await viewer(app, page, [ws], "Studio observer");
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/chat/" + child.id);
  const open = page.getByRole("button", { name: "Channel alerts", exact: true });
  const dialog = page.getByRole("dialog", { name: "Channel alerts" });
  const save = dialog.getByRole("button", { name: "Save", exact: true });
  const follow = dialog.getByRole("radio", { name: "Follow the channel default" });
  const finished = dialog.getByRole("radio", { name: "Notify me when replies finish" });
  await open.click();
  await expect(follow).toBeChecked();
  await expect(save).toBeDisabled();
  await finished.check();
  await save.click();
  await expect(dialog).toBeHidden();
  expect(await reader(read, { id }, ws)).toMatchObject({ mode: "finished", default_quiet: true });
  expect(await app.call(read, { id }, ws)).toEqual(owner);
  await page.goto(app.url + "/chat/" + id);
  await open.click();
  await expect(finished).toBeChecked();
  await follow.check();
  await save.click();
  await expect(dialog).toBeHidden();
  expect(await reader(read, { id }, ws)).toMatchObject({ mode: "default", default_quiet: true });
  expect(await app.call(read, { id }, ws)).toEqual(owner);
});

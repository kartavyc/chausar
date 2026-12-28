import type { Conversation, NoticesNow } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("an unfinished step replaces a completion alert without sending, exposing notes or retrying", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const chat = (await app.call("conversations.create", { title: "Private meeting" }, ws)) as Conversation;
  const id = chat.agent_ids[0]!;
  const address = "/agents/" + id + "?tab=details";
  await app.open(page, address, ws);
  const check = page.getByRole("switch", { name: /Check replies for unfinished work/ });
  await expect(check).not.toBeChecked();
  await check.press("Space");
  await expect(check).toBeChecked();
  await page.reload();
  await expect(check).toBeChecked();
  await expect(page.getByRole("radio", { name: /^Only when it needs me/ })).toBeChecked();

  const request = "Check which handouts I have for Friday";
  const reply = "I've checked the handouts.";
  app.ai.asked = [];
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({
        tool: { name: "runs.plan", input: { steps: [{ text: "Read private notes", state: "active" }] } },
      }),
      () => ({ tool: { name: "files.list", input: {} } }),
      () => ({ text: reply }),
    ],
  });
  await app.call("messages.send", { conversation_id: chat.id, text: request }, ws);
  const alerts = async () =>
    ((await app.call("notices.list", {}, ws)) as NoticesNow).list.filter((n) => n.kind.startsWith("agent_"));
  await expect.poll(alerts).toEqual([
    expect.objectContaining({
      title: "Review the reply",
      kind: "agent_help",
      body: "Open the chat to check the result.",
      path: "/chat/" + chat.id,
    }),
  ]);
  const told = (await alerts())[0]!;
  expect(JSON.stringify(told)).not.toMatch(/handouts|private|friday/i);
  const turns = app.ai.asked.length;
  const hindi = (await app.call("notices.list", { language: "hi" }, ws)) as NoticesNow;
  expect(hindi.list).toContainEqual(
    expect.objectContaining({
      title: "जवाब जाँचें",
      body: "नतीजा जाँचने के लिए चैट खोलें।",
      things: told.things,
    }),
  );
  await app.call("agents.update", { id, finish_check: false }, ws);
  await expect.poll(alerts).toEqual([]);
  await app.call("agents.update", { id, notify: "everything" }, ws);
  await expect.poll(alerts).toEqual([expect.objectContaining({ kind: "agent_done", things: told.things })]);
  await app.call("agents.update", { id, finish_check: true, notify: "nothing" }, ws);
  expect(await alerts()).toHaveLength(0);
  await app.open(page, told.path, ws);
  await expect(page.getByRole("article").getByText(reply, { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Review the reply" }).click();
  await expect(page.getByText("A plan step is still marked open.")).toBeVisible();
  await page.screenshot({ path: info.outputPath("finish-check.png") });
  await page.getByRole("button", { name: "Close panel" }).click();
  await app.call("agents.update", { id, finish_check: false }, ws);
  await expect(page.getByRole("button", { name: /^Last reply · / })).toBeVisible();
  expect(app.ai.asked).toHaveLength(turns);
});

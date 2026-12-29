import type { Message } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

test("the excerpt identifies the person who wrote it and hides that person when previews are off", async ({
  page,
  app,
  context,
}) => {
  const ws = await app.workspace("Retail");
  const { code } = (await app.call("devices.pair_start", {
    name: "Asha",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Asha" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string; device_id: string } };
  const member = caller(app.url, ok.token);
  const vera = (await app.call("agents.create", { name: "Vera" }, ws)) as { id: string };
  const title = "Review dates";
  const { id } = (await app.call("conversations.create", { title, agent_ids: [vera.id] }, ws)) as {
    id: string;
  };
  const conversation = { conversation_id: id };
  const words = "The review is on Wednesday";
  await member("messages.send", { ...conversation, text: words }, ws);
  const answer = async () =>
    ((await app.call("messages.list", conversation, ws)) as Message[]).find(
      (m) => m.sender.kind === "agent" && m.state === "complete",
    );
  await expect.poll(answer).toBeTruthy();
  // When a later response is deleted both excerpt and attribution must
  // rewind to the same human message, never to the default agent.
  await app.call("messages.remove", { id: (await answer())!.id }, ws);
  await expect(app.call("conversations.get", { id }, ws)).resolves.toMatchObject({
    preview: words,
    preview_sender: { kind: "person", device_id: ok.device_id },
  });
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const row = page.locator("li", { has: page.getByRole("link", { name: title, exact: true }) });
  await expect(row).toContainText("Asha: " + words);
  await expect(row).not.toContainText("Vera:");
  const prefs = await context.newPage();
  await app.open(prefs, "/settings/privacy", ws);
  await prefs.getByRole("switch", { name: /Show chat excerpts/ }).click();
  await expect(row).not.toContainText(words);
  await expect(row).not.toContainText("Asha");
  await expect(row).not.toContainText("Vera");
  await expect(row).toContainText(title);
});

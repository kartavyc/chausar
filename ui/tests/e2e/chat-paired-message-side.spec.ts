import type { Page } from "@playwright/test";
import type { Conversation, MessageSent } from "../../src/contracts";
import type { SavedMessageSide } from "../../src/features/chat/message-side";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";
import { joinReader, readerTeam } from "./paired-readers";

test("only a member and their linked login can reopen their private reply to the owner's message", async ({
  app,
  browser,
  page: member,
}) => {
  test.setTimeout(60_000);
  const team = await readerTeam(app);
  const ws = team.shared_id;
  const main = (await app.call("conversations.create", { title: "Ink handover" }, ws)) as Conversation;
  const parent = app.url + "/chat/" + main.id;
  const source = "Review the ink order";
  const title = "Indira’s estimate";
  const question = "How much blue ink should I keep aside?";
  const answer = "Reserve two blue tins.";
  app.ai.turns = [
    { when: source, steps: [() => ({ text: "Order reviewed." })] },
    { when: question, steps: [() => ({ text: answer })] },
  ];
  const sent = (await app.call(
    "messages.send",
    { conversation_id: main.id, text: source },
    ws,
  )) as MessageSent;
  await expect
    .poll(async () => ((await app.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
    .toBe("done");

  const linked = await browser.newPage();
  const peer = await browser.newPage();
  const owner = await browser.newPage();
  const row = (page: Page) => page.getByRole("article").filter({ hasText: source });
  const details = (page: Page) => page.getByRole("complementary", { name: "Details" });
  const reopen = async (page: Page) => {
    await row(page)
      .getByRole("button", { name: "Open " + title + " · Private side chat" })
      .click();
    await expect(details(page).getByText(question, { exact: true })).toBeVisible();
    await expect(details(page).getByText(answer, { exact: true })).toBeVisible();
    await expect(details(page).getByRole("link", { name: "Go to the original message" })).toHaveAttribute(
      "href",
      "/chat/" + main.id + "?message=" + sent.message_id,
    );
  };
  const sharedOnly = async (page: Page) => {
    await expect(row(page)).toBeVisible();
    await expect(row(page).getByRole("button", { name: /Private side chat/ })).toHaveCount(0);
    for (const text of [title, question, answer]) await expect(page.locator("body")).not.toContainText(text);
  };
  try {
    const first = await joinReader(app, team, member, "member");
    const second = await joinReader(app, team, linked, { linkedTo: first.id });
    const other = await joinReader(app, team, peer, "peer");
    for (const page of [member, linked, peer]) {
      const picker = page.getByRole("button", { name: /^Workspace: / });
      await picker.click();
      await page.getByRole("menuitemcheckbox", { name: "Shared handover", exact: true }).click();
      await expect(picker).toHaveAccessibleName("Workspace: Shared handover");
      await page.goto(parent);
      await expect(row(page)).toBeVisible();
    }
    await desktopComputers(owner, app, ws, []);
    await owner.goto("http://tauri.localhost/chat/" + main.id);
    await expect(row(owner)).toBeVisible();

    await row(member).getByRole("button", { name: "More for this message" }).click();
    await member.getByRole("menuitem", { name: "Start a private side chat" }).click();
    const dialog = member.getByRole("dialog", { name: "Start a private side chat" });
    await expect(dialog).toContainText("Only you can see this side chat");
    await dialog.getByRole("textbox", { name: "Name" }).fill(title);
    await dialog.getByRole("button", { name: "Open side chat" }).click();
    await details(member).locator("textarea[data-message]").fill(question);
    await details(member).getByRole("button", { name: "Send", exact: true }).click();
    await expect(details(member).getByText(answer, { exact: true })).toBeVisible();
    await details(member).getByRole("button", { name: "Close panel" }).click();

    const links = "conversations.message_sides";
    const ref = { id: main.id };
    const { ok: sides } = (await (await first.post(links, ref)).json()) as { ok: SavedMessageSide[] };
    expect(sides).toEqual([{ id: expect.any(String), message_id: sent.message_id, title }]);
    const transcript = { conversation_id: sides[0]!.id };
    await expect(app.call(links, ref, ws)).resolves.toEqual([]);
    const history = await app.call("messages.list", { conversation_id: main.id }, ws);
    expect(JSON.stringify(history)).not.toContain(question);
    expect(JSON.stringify(history)).not.toContain(answer);
    await expect(app.call("messages.list", transcript, ws)).rejects.toThrow();
    expect(await (await other.post(links, ref)).json()).toEqual({ ok: [] });
    expect((await other.post("messages.list", transcript)).status()).toBe(404);

    await Promise.all([member, linked, owner, peer].map((page) => page.reload()));
    await sharedOnly(owner);
    await sharedOnly(peer);
    await reopen(member);
    await reopen(linked);

    await app.call("devices.revoke", { id: second.id });
    const denied = linked.getByRole("heading", { name: /does not know this device/ });
    await expect(denied).toBeVisible();
    await linked.reload();
    await expect(denied).toBeVisible();
    await expect(linked.locator("body")).not.toContainText(answer);
    expect((await second.post("messages.list", transcript)).status()).toBe(401);
    await member.goto(parent);
    await reopen(member);

    await app.call("devices.set_role", { id: first.id, role: "viewer" });
    await expect(details(member).getByText(answer)).toHaveCount(0);
    await member.reload();
    await sharedOnly(member);
    expect((await first.post("messages.list", transcript)).status()).toBe(404);

    // Reinstating the role starts a new grant, without the previous private history.
    await app.call("devices.set_role", { id: first.id, role: "member" });
    await member.goto(parent);
    await sharedOnly(member);
    expect(await (await first.post(links, ref)).json()).toEqual({ ok: [] });
    expect((await first.post("messages.list", transcript)).status()).toBe(404);
  } finally {
    await Promise.all([linked.close(), peer.close(), owner.close()]);
  }
});

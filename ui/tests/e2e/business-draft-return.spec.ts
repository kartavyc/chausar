import type { Conversation, File, Message, MessageSent } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test, type Stage } from "./fixtures";

const title = "Meera wedding quote";
const name = "Meera.txt";
const path = "Quotes/" + name;
const desktop = "http://tauri.localhost";

async function quote(app: Stage, business: string, item: string, before: string, after: string) {
  const ws = await app.workspace(business);
  const chat = (await app.call("conversations.create", { title }, ws)) as Conversation;
  const file = (await app.call("files.write", { path, text: before }, ws)) as File;
  const request = "Update Meera's quote to " + after + " and attach the revision.";
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({
        tool: { name: "files.write", input: { path, text: after, expect_version: 1, attach_to_reply: true } },
      }),
      () => ({ text: "Here is the revised quote for " + item + "." }),
    ],
  });
  const input = { conversation_id: chat.id };
  const sent = (await app.call(
    "messages.send",
    { ...input, text: request, files: [file.id] },
    ws,
  )) as MessageSent;
  const messages = () => app.call("messages.list", input, ws) as Promise<Message[]>;
  const reply = async () =>
    (await messages()).find((m) => m.sender.kind === "agent" && m.state === "complete");
  await expect
    .poll(async () => (await reply())?.parts, { timeout: 14000 })
    .toContainEqual(expect.objectContaining({ type: "file", file_id: file.id, version: 2 }));
  const result = (await reply())!;
  // The working copy has moved on since the attachment was delivered.
  await app.call("files.write", { path, text: "Unshared cost notes for " + item, expect_version: 2 }, ws);
  return {
    ws,
    business,
    item,
    before,
    after,
    messages,
    source: desktop + "/chat/" + chat.id + "?message=",
    original: sent.message_id,
    revision: result.id,
    saved: "Check the deposit for " + item + ".",
    active: "Confirm Friday delivery for " + item + ".",
  };
}

type Quote = Awaited<ReturnType<typeof quote>>;

test("same-named quotes reopen the right chat, versions and unsent drafts after switching businesses", async ({
  app,
  page,
}) => {
  const print = await quote(
    app,
    "Kite Press",
    "invitations",
    "100 invitations at ₹40",
    "120 invitations at ₹38",
  );
  const sweets = await quote(
    app,
    "Rose Sweets",
    "gift boxes",
    "50 gift boxes at ₹250",
    "60 gift boxes at ₹240",
  );
  await desktopComputers(page, app, print.ws, []);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(desktop + "/");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const business = (q: Quote) => nav.getByRole("button", { name: "Workspace: " + q.business, exact: true });
  const editor = page.locator("[data-screen-composer] textarea[data-message]");
  const more = page.getByRole("button", { name: "More actions", exact: true });

  async function switchTo(from: Quote, to: Quote) {
    await business(from).click();
    await page.getByRole("menuitemcheckbox", { name: to.business, exact: true }).click();
    await expect(business(to)).toBeVisible();
  }

  async function openResult(q: Quote, other: Quote, expectedDraft: string) {
    await expect(business(q)).toBeVisible();
    const tools = nav.getByRole("button", { name: "Tools", exact: true });
    if ((await tools.getAttribute("aria-expanded")) === "false") await tools.click();
    await nav.getByRole("link", { name: "Files", exact: true }).click();
    await page.getByRole("link", { name: "Agent results", exact: true }).click();
    const results = page.getByRole("list", { name: "Agent results", exact: true });
    await expect(results.getByRole("listitem")).toHaveCount(1);
    await results.getByRole("button", { name: "Open result " + name }).click();
    const preview = page.getByRole("dialog", { name, exact: true });
    await expect(preview).toContainText("Version 2");
    await expect(preview.getByText(q.after, { exact: true })).toBeVisible();
    await expect(preview).not.toContainText(other.item);
    await preview.getByRole("link", { name: "Go to source message in " + title }).click();
    await expect(page).toHaveURL(q.source + q.revision);
    await expect(page.locator("article#" + q.revision)).toContainText(name);
    await expect(page.getByRole("main")).not.toContainText(other.item);
    await expect(editor).toHaveValue(expectedDraft);
  }

  async function leaveDrafts(q: Quote) {
    await editor.fill(q.saved);
    await more.click();
    await page.getByRole("menuitem", { name: "Set aside" }).click();
    await expect(editor).toHaveValue("");
    await editor.fill(q.active);
  }

  async function review(q: Quote, other: Quote) {
    await openResult(q, other, q.active);
    await page.getByRole("button", { name: "Files and results" }).click();
    const picker = page.getByRole("dialog", { name: "Files and results" });
    const rows = picker.getByRole("listitem");
    await expect(rows).toHaveCount(2);
    await rows
      .filter({ hasText: "Saved and attached · Version 2" })
      .getByRole("button", { name: "History of " + name })
      .click();
    await picker.getByRole("button", { name: "Compare versions" }).click();
    const diff = page.getByRole("dialog", { name: "Compare versions" });
    await expect(diff).toContainText(q.before);
    await expect(diff).toContainText(q.after);
    await expect(diff).not.toContainText(other.item);
    await expect(diff).not.toContainText("Unshared cost notes");
    await diff.getByRole("button", { name: "Go to message for version 1" }).click();
    await expect(page).toHaveURL(q.source + q.original);
    await expect(editor).toHaveValue(q.active);
    await more.click();
    await page.getByRole("menuitem", { name: "Saved drafts (1)" }).click();
    const shelf = page.getByRole("dialog", { name: "Saved drafts" });
    await expect(shelf.getByRole("listitem")).toContainText(q.saved);
    await expect(shelf).not.toContainText(other.item);
    await shelf.getByRole("button", { name: "Open draft", exact: true }).click();
    await expect(editor).toHaveValue(q.saved);
  }

  await openResult(print, sweets, "");
  await leaveDrafts(print);
  await switchTo(print, sweets);
  await openResult(sweets, print, "");
  await leaveDrafts(sweets);
  await switchTo(sweets, print);
  await review(print, sweets);
  await page.reload();
  await expect(editor).toHaveValue(print.saved);
  await switchTo(print, sweets);
  await review(sweets, print);
  for (const q of [print, sweets]) {
    expect((await q.messages()).map((m) => m.id)).toEqual([q.revision, q.original]);
  }
});

import type { Conversation, File, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("compare chat revisions on a narrow window and return to the exact source without losing a draft", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Proofreading desk");
  const { id } = (await app.call("conversations.create", { title: "Print review" }, ws)) as Conversation;
  const path = "Briefs/Print.txt";
  const input = { conversation_id: id };
  const messages: string[] = [];
  for (const text of ["Proof on Monday", "Proof on Tuesday", "Proof on Friday"]) {
    const file = (await app.call(
      "files.write",
      { path, text, expect_version: messages.length || undefined },
      ws,
    )) as File;
    const sent = (await app.call(
      "messages.send",
      { ...input, text: "Review this draft", files: [file.id] },
      ws,
    )) as { message_id: string };
    messages.push(sent.message_id);
    await expect
      .poll(
        async () =>
          ((await app.call("messages.list", input, ws)) as Message[]).filter(
            (m) => m.sender.kind === "agent" && m.state === "complete",
          ).length,
      )
      .toBe(messages.length);
  }
  await app.call("files.write", { path, text: "Private later changes", expect_version: 3 }, ws);
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + id, ws);
  const draft = page.locator("textarea[data-message]").last();
  await draft.fill("Keep this question");
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Files and results" }).click();
  const results = page.getByRole("dialog", { name: "Files and results" });
  await results.getByRole("button", { name: "History of Print.txt" }).first().press("Enter");
  const compare = results.getByRole("button", { name: "Compare versions" });
  await compare.press("Enter");
  const view = page.getByRole("dialog", { name: "Compare versions" });
  await expect(view).toContainText("Proof on Tuesday");
  await expect(view).toContainText("Proof on Friday");
  await expect(view).not.toContainText("Private later changes");
  await page.keyboard.press("Escape");
  await expect(compare).toBeFocused();
  await compare.press("Enter");
  await view.getByRole("combobox", { name: "Earlier version" }).click();
  await page.getByRole("option", { name: "Version 1", exact: true }).click();
  await expect(view).toContainText("Proof on Monday");
  await expect(view).not.toContainText("Proof on Tuesday");
  expect(await view.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("comparison-narrow.png"), animations: "disabled" });
  await view.getByRole("button", { name: "Go to message for version 1" }).press("Enter");
  await expect(view).toBeHidden();
  await expect(page).toHaveURL(new RegExp("/chat/" + id + "\\?message=" + messages[0]));
  await expect(draft).toHaveValue("Keep this question");
});

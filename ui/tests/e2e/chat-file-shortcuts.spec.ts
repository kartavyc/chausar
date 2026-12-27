import type { Conversation, File, MessageSend } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("workspace file suggestions search names only and keep the version chosen by the user", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Design studio");
  const path = "Reports/June brief.txt";
  const file = (await app.call("files.write", { path, text: "A private figure" }, ws)) as File;
  await app.call("files.write", { path: "Other notes.txt", text: "June reception" }, ws);
  await app.call("files.write", { path: "Photography/June portrait.txt", text: "Other private figure" }, ws);
  const other = await app.workspace("Second studio");
  await app.call("files.write", { path: "June proposal.txt", text: "Second studio" }, other);
  const searches: Record<string, unknown>[] = [];
  const sends: MessageSend[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "files.search") searches.push(frame.input);
      if (frame.op === "messages.send") sends.push(frame.input);
      server.send(raw);
    });
  });
  const { id } = (await app.call("conversations.create", { title: "June review" }, ws)) as Conversation;
  await app.open(page, "/chat/" + id, ws);
  const box = page.locator("textarea[data-message]").last();
  await box.fill("Summarise this for studio@example.com");
  await box.press("End");
  await box.pressSequentially(" @fil");
  await page.getByRole("option", { name: /Attach a workspace file/ }).click();
  await expect(box).toHaveValue("Summarise this for studio@example.com @file:");
  expect(searches).toEqual([]);
  await box.pressSequentially("jun");
  await expect(page.getByRole("option", { name: /June brief/ })).toBeVisible();
  const matches = page.getByRole("listbox", { name: "Attach a workspace file" });
  await expect(matches).toContainText("June portrait");
  await expect(matches).not.toContainText("Other notes");
  await expect(matches).not.toContainText("private figure");
  await expect(matches).not.toContainText("June proposal");
  await expect(matches).toContainText("Version 1");
  expect(searches.at(-1)).toMatchObject({ query: "jun", names_only: true });
  await page.screenshot({ path: info.outputPath("file-choices.png") });
  await box.press("ArrowDown");
  await expect(matches.getByRole("option").nth(1)).toHaveAttribute("aria-selected", "true");
  await matches.getByRole("option", { name: /June brief/ }).click();
  const remove = page.getByRole("button", { name: "Remove June brief.txt", exact: true });
  await expect(remove).toBeVisible();
  await expect(box).toHaveValue("Summarise this for studio@example.com ");
  await page.reload();
  await expect(remove).toBeVisible();
  await app.call("files.write", { path, text: "Updated figure", expect_version: 1 }, ws);
  await box.press("End");
  await box.pressSequentially("@file:jun");
  await expect(page.getByRole("option", { name: /June portrait/ })).toBeVisible();
  await expect(page.getByRole("option", { name: /June brief/ })).toHaveCount(0);
  await box.press("Escape");
  await expect(matches).not.toBeVisible();
  await expect(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  await box.press("Enter");
  await page.getByRole("button", { name: "Remove unfinished search" }).click();
  await expect(box).toHaveValue("Summarise this for studio@example.com ");
  await box.fill("Summarise the brief");
  await box.press("Enter");
  await expect(page.getByText(/June brief.txt changed or was removed/).first()).toBeVisible();
  expect(sends).toHaveLength(0);
  await remove.click();
  await box.press("End");
  await box.pressSequentially(" /file:bri");
  await expect(page.getByRole("option", { name: /June brief/ })).toContainText("Version 2");
  await box.press("Enter");
  await expect(remove).toBeVisible();
  expect(sends).toHaveLength(0);
  await box.press("Enter");
  await expect.poll(() => sends.length).toBe(1);
  expect(sends[0]?.expect_files?.[0]).toMatchObject({ id: file.id, version: 2 });
});

test("the file and app menus open from a slash command without submitting a draft", async ({ page, app }) => {
  const ws = await app.workspace("Shortcuts");
  await app.open(page, "/chat/new", ws);
  const box = page.locator("textarea[data-message]").last();
  for (const [command, title] of [
    ["/file", "Browse workspace"],
    ["/connect", "Connect an app"],
  ] as const) {
    await box.fill("draft to keep");
    await box.press("Home");
    await box.pressSequentially(command);
    await expect(page.getByRole("option", { name: new RegExp(command) })).toBeVisible();
    await box.press("Enter");
    const dialog = page.getByRole("dialog", { name: title });
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).not.toBeVisible();
    await expect(box).toHaveValue("draft to keep");
    await expect(box).toBeFocused();
  }
  expect(await app.call("conversations.list", {}, ws)).toHaveLength(0);
});

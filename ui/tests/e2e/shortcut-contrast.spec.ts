import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const colorScheme of ["light", "dark"] as const) {
  test(`a focused shortcut and the delete confirmation stay legible in ${colorScheme} mode`, async ({
    page,
    app,
  }) => {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    const ws = await app.workspace("Shortcut check");
    const chat = (await app.call("conversations.create", { title: "Keep me" }, ws)) as Conversation;
    await app.open(page, "/chat/" + chat.id, ws);
    const hide = page.getByRole("button", { name: "Hide sidebar" });
    await hide.focus();
    await expect(page.locator("textarea[data-message]")).toBeVisible();
    await expect(hide).toBeFocused();
    // Radix repeats the label for screen readers, so look at the visual key as well.
    const key = page.locator("[data-radix-popper-content-wrapper] kbd").first();
    await expect(key).toBeVisible();
    const labelColor = await key.evaluate((k) => getComputedStyle(k.parentElement!).color);
    await expect.soft(key).toHaveCSS("color", labelColor, { timeout: 1000 });
    await page.keyboard.press("Escape");
    await page.getByRole("button", { name: "More for this conversation" }).click();
    await page.getByRole("menuitem", { name: "Delete", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Delete this conversation?" });
    await expect(dialog.getByRole("button", { name: "Delete chat", exact: true })).toBeEnabled();
    const check = await new AxeBuilder({ page })
      .include("[role=dialog]")
      .withRules(["color-contrast"])
      .analyze();
    expect.soft(check.violations.map((entry) => entry.id)).toEqual([]);
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toBeHidden();
  });
}

async function holdChat(page: Page, id: string) {
  let paused = true;
  const pending: (() => void)[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const req = JSON.parse(raw.toString());
      if (paused && req.op === "conversations.get" && req.input.id === id) {
        pending.push(() => server.send(raw));
      } else server.send(raw);
    });
  });
  return {
    waiting: () => expect.poll(() => pending.length).toBeGreaterThan(0),
    release: () => {
      paused = false;
      for (const resume of pending) resume();
    },
  };
}

test("a slow conversation keeps the focused header button when the composer appears", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Keyboard check");
  const chat = (await app.call("conversations.create", { title: "Slow chat" }, ws)) as Conversation;
  const hold = await holdChat(page, chat.id);
  await app.open(page, "/chat/" + chat.id, ws);
  const hide = page.getByRole("button", { name: "Hide sidebar" });
  await hide.focus();
  await expect(hide).toBeFocused();
  await hold.waiting();
  const composer = page.locator("textarea[data-message]");
  await expect(composer).toBeHidden();
  hold.release();
  await expect(composer).toBeVisible();
  await expect(hide).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("button", { name: "Show sidebar" })).toBeVisible();
});

test("a keyboard chat jump respects a search begun while the conversation is loading", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Chat filter");
  const create = async (title: string) =>
    (await app.call("conversations.create", { title }, ws)) as Conversation;
  const first = await create("First review");
  const next = await create("Brighton review");
  const hold = await holdChat(page, next.id);
  await app.open(page, "/chat/" + first.id, ws);
  const composer = page.locator("#main [data-chat-main] textarea[data-message]");
  await expect(composer).toBeVisible();
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  await page.getByRole("link", { name: "Brighton review" }).press("Enter");
  await expect(page).toHaveURL(app.url + "/chat/" + next.id);
  await hold.waiting();
  await expect(composer).toBeHidden();
  const search = page.getByRole("textbox", { name: "Search conversations" });
  await search.fill("Bright");
  await expect(page.getByRole("link", { name: "Brighton review" })).toBeVisible();
  await expect(page.getByRole("link", { name: "First review" })).toBeHidden();
  hold.release();
  await expect(composer).toBeVisible();
  await expect(search).toBeFocused();
  await page.keyboard.type("on");
  await expect(search).toHaveValue("Brighton");
  await expect(composer).toHaveValue("");
});

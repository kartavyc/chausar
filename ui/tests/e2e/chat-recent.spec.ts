import type { Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

const list = (page: Page) => page.getByRole("listbox", { name: "Recent chats" });
const create = (app: Stage, ws: string, title: string) =>
  app.call("conversations.create", { title }, ws) as Promise<Conversation>;
const editor = (page: Page) => page.locator("#main textarea[data-message]");
async function desktop(app: Stage, page: Page, ws: string, mac: boolean) {
  await page.addInitScript(
    ({ token, url, mac }) => {
      Object.defineProperty(navigator, "platform", { value: mac ? "MacIntel" : "Linux x86_64" });
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
    },
    { token: app.token, url: app.url, mac },
  );
  const first = await create(app, ws, "Interview leads");
  const second = await create(app, ws, "Client brief");
  const third = await create(app, ws, "Weekly review");
  await app.call("conversations.update", { id: first.id, pinned: true }, ws);
  await app.call("conversations.pause", { id: first.id }, ws);
  await app.open(page, "/chat/" + first.id, ws);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  await page.getByRole("link", { name: /Client brief/ }).click();
  await editor(page).fill("Private wording for this client");
  await page.getByRole("link", { name: /Weekly review/ }).click();
  await expect(editor(page)).toHaveValue("");
  await expect(page).toHaveURL(app.url + "/chat/" + third.id);
  return { first, second, third };
}

for (const mac of [true, false])
  test(
    "recent chats use physical Control on " + (mac ? "Mac" : "other desktops") + " and preserve drafts",
    async ({ app, page }, info) => {
      const ws = await app.workspace("Weekly projects");
      const { first, second, third } = await desktop(app, page, ws, mac);
      await editor(page).focus();
      await page.keyboard.press("Control+Tab");
      await expect(page).toHaveURL(app.url + "/chat/" + second.id);
      await expect(editor(page)).toHaveValue("Private wording for this client");
      await expect(list(page)).toBeHidden();
      await page.keyboard.press("Control+Tab");
      await expect(page).toHaveURL(app.url + "/chat/" + third.id);
      await page.keyboard.down("Control");
      await page.keyboard.press("Tab");
      const menu = list(page);
      await expect(menu).toBeVisible();
      const selected = menu.getByRole("option", { selected: true });
      await expect(selected).toContainText("Client brief");
      await expect(selected).toContainText("Draft");
      await expect(menu).not.toContainText("Private wording");
      const pinned = menu.getByRole("option", { name: /Interview leads/ });
      await expect(pinned).toContainText("Paused");
      await expect(pinned.getByLabel("Pinned")).toBeVisible();
      await page.screenshot({ path: info.outputPath("held.png") });
      await page.keyboard.press("Tab");
      await expect(selected).toContainText("Interview leads");
      await page.keyboard.press("Shift+Tab");
      await expect(selected).toContainText("Client brief");
      await page.keyboard.press("Escape");
      await page.keyboard.up("Control");
      await expect(menu).toBeHidden();
      await expect(page).toHaveURL(app.url + "/chat/" + third.id);
      await page.keyboard.down("Control");
      await page.keyboard.press("Shift+Tab");
      await expect(menu).toBeVisible();
      await expect(selected).toContainText("Interview leads");
      await page.keyboard.up("Control");
      await expect(page).toHaveURL(app.url + "/chat/" + first.id);
    },
  );

test("recent chats cancel on blur or archive, and leaves an open dialog alone", async ({ app, page }) => {
  const ws = await app.workspace("Cancellation");
  const { second, third } = await desktop(app, page, ws, true);
  await page.keyboard.down("Control");
  await page.keyboard.press("Tab");
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.keyboard.up("Control");
  await expect(page).toHaveURL(app.url + "/chat/" + third.id);
  await page.keyboard.down("Control");
  await page.keyboard.press("Tab");
  await expect(list(page)).toBeVisible();
  await app.call("conversations.archive", { id: second.id }, ws);
  await expect(list(page)).toBeHidden();
  await page.keyboard.up("Control");
  await page.keyboard.press("Meta+/");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await page.keyboard.press("Control+Tab");
  await expect(page).toHaveURL(app.url + "/chat/" + third.id);
  await expect(list(page)).toBeHidden();
});

test("web leaves browser tabs alone and Quick switch opens keyboard choices for this workspace only", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Client work");
  const other = await app.workspace("Private");
  await create(app, other, "Personal journal");
  const a = await create(app, ws, "Client one");
  const b = await create(app, ws, "Client two");
  await app.open(page, "/chat/" + a.id, ws);
  await expect(editor(page)).toBeVisible();
  expect(
    await editor(page).evaluate((el) =>
      el.dispatchEvent(
        new KeyboardEvent("keydown", { key: "Tab", ctrlKey: true, bubbles: true, cancelable: true }),
      ),
    ),
  ).toBe(true);
  await page.getByRole("button", { name: "Quick switch" }).click();
  await page.getByRole("button", { name: "Recently opened" }).click();
  const menu = list(page);
  await expect(menu).toBeVisible();
  await expect(menu).toBeFocused();
  await expect(menu).not.toContainText("Personal journal");
  await expect(menu.getByRole("option", { selected: true })).toContainText("Client two");
  await page.keyboard.press("ArrowUp");
  await expect(menu.getByRole("option", { selected: true })).toContainText("Client one");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(app.url + "/chat/" + b.id);
});

test("changing the shortcut releases Control Tab and the close button cancels selection", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Personal shortcuts");
  const { third } = await desktop(app, page, ws, false);
  await app.open(page, "/settings/shortcuts", ws);
  const change = page.getByRole("button", { name: "Change the shortcut for Recent chats", exact: true });
  await change.click();
  await page.keyboard.press("Control+Shift+j");
  await expect(change).toContainText("J");
  await app.open(page, "/chat/" + third.id, ws);
  await editor(page).focus();
  await page.keyboard.press("Control+Tab");
  await expect(page).toHaveURL(app.url + "/chat/" + third.id);
  await page.keyboard.press("Control+Shift+j");
  const menu = list(page);
  await expect(menu).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(
    page.getByRole("dialog", { name: "Recent chats" }).getByRole("button", { name: "Close" }),
  ).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu).toBeHidden();
  await expect(page).toHaveURL(app.url + "/chat/" + third.id);
});

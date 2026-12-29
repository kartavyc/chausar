import type { Conversation } from "../../src/contracts";
import { test, expect } from "./fixtures";

test("keyboard chat switching follows pinned and filtered rows and preserves draft, Find and input focus", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Week one");
  const create = async (title: string) =>
    (await app.call("conversations.create", { title }, ws)) as Conversation;
  const first = await create("Client one");
  const second = await create("Client two");
  await create("Supplier");
  await app.call("conversations.update", { id: first.id, pinned: true }, ws);
  await app.open(page, "/chat/" + first.id, ws);
  const message = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await message.fill("Keep this draft private to Client one.");
  await page.keyboard.press("Alt+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(first.id + "$"));
  const filter = page.getByRole("textbox", { name: "Search conversations" });
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  await expect(history).toHaveAttribute("aria-expanded", "false");
  await message.press("Escape");
  await expect(page.getByRole("link", { name: "Client one" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(history).toBeFocused();
  await history.click();
  await expect(filter).toBeFocused();
  await filter.fill("Client");
  await expect(page.getByRole("link", { name: "Supplier" })).toBeHidden();
  await message.focus();
  await page.keyboard.press("Escape");
  const one = page.getByRole("link", { name: "Client one" });
  const two = page.getByRole("link", { name: "Client two" });
  await expect(one).toBeFocused();
  await page.keyboard.press("Alt+Shift+ArrowDown");
  await expect(page).toHaveURL(new RegExp(second.id + "$"));
  await expect(two).toBeFocused();
  await expect(filter).toHaveValue("Client");
  await expect(message).toHaveValue("");
  await page.keyboard.press("Alt+Shift+ArrowUp");
  await expect(one).toBeFocused();
  await page.keyboard.press("ControlOrMeta+i");
  await expect(message).toBeFocused();
  await expect(message).toHaveValue("Keep this draft private to Client one.");
  expect(
    await message.evaluate((node) =>
      node.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "f",
          code: "KeyF",
          ctrlKey: !/Mac/.test(navigator.platform),
          metaKey: /Mac/.test(navigator.platform),
          bubbles: true,
          cancelable: true,
        }),
      ),
    ),
  ).toBe(true);
  await page.keyboard.press("Alt+Shift+f");
  const find = page.getByRole("searchbox", { name: "Words to find" });
  await expect(find).toBeFocused();
  await page.keyboard.press("ControlOrMeta+Shift+o");
  await expect(page).toHaveURL(new RegExp(first.id + "$"));
  await page.keyboard.press("Escape");
  await expect(find).toBeHidden();
  await page.keyboard.press("ControlOrMeta+/");
  const keys = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(keys).toContainText("Focus message box");
  await page.screenshot({ path: info.outputPath("chat-keys.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(keys).toBeHidden();
  await page.keyboard.press("ControlOrMeta+Shift+o");
  await expect(page).toHaveURL(/chat\/new$/);
  await expect(filter).toHaveValue("Client");
});
test("a custom composer shortcut works across reloads and the old shortcut is released", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("New keys");
  await app.open(page, "/settings/shortcuts", ws);
  const change = page.getByRole("button", { name: "Change the shortcut for Focus message box" });
  await change.click();
  await page.keyboard.press("ControlOrMeta+Shift+j");
  await expect(change).toContainText("J");
  await app.open(page, "/chat/new", ws);
  const message = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await expect(message).toBeVisible();
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const anchor = page.getByRole("button", { name: "Filter conversations" });
  await anchor.focus();
  await page.keyboard.press("ControlOrMeta+i");
  await expect(anchor).toBeFocused();
  await page.keyboard.press("ControlOrMeta+Shift+j");
  await expect(message).toBeFocused();
});

test("the command palette can move focus to chat and the browser keeps control of text formatting", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Keys");
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "Linux x86_64" }));
  await app.open(page, "/chat/new", ws);
  const main = page.getByRole("textbox", { name: "Message Chausar" }).first();
  await expect(main).toBeVisible();
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const anchor = page.getByRole("button", { name: "Filter conversations" });
  await anchor.focus();
  await page.keyboard.press("Control+Shift+p");
  const search = page.getByRole("dialog").getByRole("combobox");
  await search.fill(">Focus message box");
  await search.press("Enter");
  await expect(search).toBeHidden();
  await expect(main).toBeFocused();
  await anchor.focus();
  await page.keyboard.press("Control+i");
  await expect(main).toBeFocused();
  const filter = page.getByRole("textbox", { name: "Search conversations" });
  await filter.fill("Typing here");
  await page.keyboard.press("Control+i");
  await expect(filter).toBeFocused();
});

test("choosing from desktop history keeps the search and keyboard row for that visit only", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("History navigation");
  const chat = (await app.call("conversations.create", { title: "Friday orders" }, ws)) as Conversation;
  await app.call("conversations.create", { title: "Monday orders" }, ws);
  await app.open(page, "/chat", ws);
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  const search = page.getByRole("textbox", { name: "Search conversations" });
  const selected = page.getByRole("link", { name: chat.title, exact: true });
  const other = page.getByRole("link", { name: "Monday orders", exact: true });
  await search.fill("Friday");
  await expect(other).toBeHidden();
  await selected.press("Enter");
  await expect(page).toHaveURL(app.url + "/chat/" + chat.id);
  await expect(history).toHaveAttribute("aria-expanded", "true");
  await expect(selected).toBeFocused();
  await expect(search).toHaveValue("Friday");
  await expect(other).toBeHidden();
  await page.reload();
  await expect(history).toHaveAttribute("aria-expanded", "false");
  await history.click();
  await expect(search).toHaveValue("");
  await expect(other).toBeVisible();
});

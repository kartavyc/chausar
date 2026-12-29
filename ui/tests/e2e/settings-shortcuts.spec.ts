import type { Page } from "@playwright/test";
import type { Conversation } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function desktop(app: Stage, page: Page) {
  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
      Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } });
    },
    { url: app.url, token: app.token },
  );
  const ws = await app.workspace("Key studio");
  await app.open(page, "/settings/shortcuts", ws);
  await expect(page.getByRole("heading", { name: "Fixed shortcuts" })).toBeVisible();
  return ws;
}

const change = (page: Page, title: string) =>
  page.getByRole("button", { name: "Change the shortcut for " + title, exact: true });
async function bind(page: Page, title: string, combo: string) {
  const button = change(page, title);
  await button.click();
  await expect(button).toBeFocused();
  await page.keyboard.press(combo);
  await expect(button).toHaveAttribute("aria-pressed", "false");
}

test("recording protects fixed keys, explains conflicts and lets the keyboard leave", async ({
  app,
  page,
}) => {
  await desktop(app, page);
  await expect(change(page, "Settings")).toHaveCount(0);
  await expect(change(page, "Stop everything agents are doing")).toHaveCount(0);
  const search = change(page, "Search");
  await search.press("Enter");
  await expect(search).toHaveAccessibleDescription(/Press keys.*Esc/);
  const alert = page.getByRole("alert");
  for (const [key, reason] of [
    ["x", "function key"],
    ["Control+c", "reserved"],
    ["Control+,", "Settings"],
    ["Alt+Shift+s", "Stop everything"],
    ["Control+.", "Stop"],
    ["Control+Shift+Digit4", "Switch computer"],
    ["Control+0", "Zoom"],
    ["Control+Enter", "Send"],
    ["Control+Shift+e", "New agent"],
  ] as const) {
    await page.keyboard.press(key);
    await expect(alert).toContainText(reason);
    await expect(search).toHaveAttribute("aria-pressed", "true");
  }
  await page.keyboard.press("Escape");
  await expect(search).toContainText("Ctrl+K");
  await expect(alert).toHaveCount(0);
  await search.press("Enter");
  await page.keyboard.press("Tab");
  await expect(search).not.toBeFocused();
  await expect(search).toHaveAttribute("aria-pressed", "false");
  await expect(page.getByRole("button", { name: "Reset all shortcuts" })).toBeDisabled();
});

test("clearing, reusing and restoring keys never silently displaces another command", async ({
  app,
  page,
}) => {
  await desktop(app, page);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await button("No shortcut for Search").click();
  await expect(change(page, "Search")).toBeFocused();
  await bind(page, "Keyboard shortcuts", "Control+k");
  await button("Reset the shortcut for Search").click();
  await expect(page.getByRole("alert")).toContainText("Keyboard shortcuts");
  await page.reload();
  await expect(change(page, "Search")).toHaveText("Set");
  const field = page.getByPlaceholder("Search settings");
  await field.fill("abc");
  await field.press("Control+k");
  await expect(field).toBeFocused();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await field.clear();
  await change(page, "Search").focus();
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await page.keyboard.press("Escape");
  await button("Reset the shortcut for Keyboard shortcuts").click();
  await button("Reset the shortcut for Search").click();
  await expect(change(page, "Search")).toHaveText("Ctrl+K");
  await bind(page, "Search", "Control+Shift+j");
  await bind(page, "New agent", "Control+Shift+u");
  await button("Reset all shortcuts").click();
  await page.reload();
  await expect(change(page, "New agent")).toHaveText("Ctrl+Shift+E");
  await expect(change(page, "Search")).toHaveText("Ctrl+K");
});

test("desktop bindings drive chat, navigation, search and agent creation after reload", async ({
  app,
  page,
}) => {
  const ws = await desktop(app, page);
  const first = (await app.call("conversations.create", { title: "Morning" }, ws)) as Conversation;
  const second = (await app.call("conversations.create", { title: "Evening" }, ws)) as Conversation;
  for (const [title, combo] of [
    ["Search", "F2"],
    ["Show or hide the sidebar", "F3"],
    ["New conversation", "F4"],
    ["Back", "F7"],
    ["Forward", "F8"],
    ["New agent", "F9"],
    ["Next conversation", "Control+Shift+j"],
    ["Previous conversation", "Control+Shift+k"],
    ["Focus message box", "Shift+Escape"],
    ["Find in this conversation", "Control+Shift+f"],
  ] as const)
    await bind(page, title, combo);
  await page.reload();
  const search = change(page, "Search");
  await search.focus();
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.keyboard.press("F2");
  await expect(page.getByRole("dialog").getByRole("combobox")).toBeVisible();
  await page.keyboard.press("Escape");
  await search.focus();
  await page.keyboard.press("F3");
  const sidebar = page.getByRole("button", { name: "Show sidebar", exact: true });
  await expect(sidebar).toBeVisible();
  await page.keyboard.press("F4");
  await expect(page).toHaveURL(/\/chat\/new$/);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  const filter = page.getByRole("button", { name: "Filter conversations" });
  await filter.focus();
  await page.keyboard.press("F7");
  await expect(page).toHaveURL(/\/settings\/shortcuts$/);
  await search.focus();
  await page.keyboard.press("F8");
  await expect(page).toHaveURL(/\/chat\/new$/);
  await page.getByRole("button", { name: "Conversations", exact: true }).click();
  await page.getByRole("link", { name: "Morning" }).click();
  await filter.focus();
  await page.keyboard.press("Control+Shift+j");
  await expect(page).toHaveURL(app.url + "/chat/" + second.id);
  await page.keyboard.press("Control+Shift+k");
  await expect(page).toHaveURL(app.url + "/chat/" + first.id);
  const message = page.locator("#main textarea[data-message]");
  await expect(page.getByRole("heading", { name: "Morning", exact: true })).toBeVisible();
  await expect(message).toBeVisible();
  // Start outside the editor so a default composer focus cannot pass
  // this check without the recorded shortcut actually moving focus.
  await sidebar.focus();
  await expect(sidebar).toBeFocused();
  await expect(page.getByRole("tooltip")).toContainText("Show sidebar");
  await page.keyboard.press("Shift+Escape");
  await expect(message).toBeFocused();
  await expect(filter).toBeVisible();
  await message.fill("Leave this here");
  await message.press("Control+Shift+j");
  await expect(page).toHaveURL(app.url + "/chat/" + first.id);
  await message.press("Control+Shift+f");
  await expect(page.getByRole("searchbox", { name: "Words to find" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(message).toHaveValue("Leave this here");
  await filter.focus();
  await page.keyboard.press("F9");
  await expect(page.getByRole("dialog", { name: "New agent" })).toBeVisible();
});

test("Hindi recording feedback names the conflicting action", async ({ app, page }) => {
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/settings/shortcuts", await app.workspace("कमल"));
  const change = page.getByRole("button", { name: "खोजें का शॉर्टकट बदलें", exact: true });
  await change.press("Enter");
  await page.keyboard.press("ControlOrMeta+Shift+e");
  await expect(page.getByRole("alert")).toContainText("नया एजेंट");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "तय शॉर्टकट" })).toBeVisible();
});

test("clearing a defaultless binding, recovering corrupt prefs and launching dialogs from the command menu keep focus and fixed keys intact", async ({
  app,
  page,
}) => {
  await page.addInitScript(() => {
    if (!localStorage.getItem("chausar.prefs")) {
      localStorage.setItem(
        "chausar.prefs",
        JSON.stringify({
          shortcuts: {
            settings: "",
            "agents.stop_all": "f2",
            search: "mod+,",
            light: "",
          },
        }),
      );
    }
  });
  await desktop(app, page);
  await expect(change(page, "Search")).toHaveText("Ctrl+K");
  await expect(page.getByRole("button", { name: "Reset all shortcuts" })).toBeDisabled();
  await expect(page.getByText("Agent dock", { exact: true })).toBeVisible();

  await bind(page, "Light appearance", "F10");
  await expect(page.getByRole("button", { name: "Reset all shortcuts" })).toBeEnabled();
  await page.getByRole("button", { name: "No shortcut for Light appearance", exact: true }).click();
  await expect(change(page, "Light appearance")).toBeFocused();
  await expect(change(page, "Light appearance")).toHaveText("Set");
  await expect(page.getByRole("button", { name: "Reset the shortcut for Light appearance" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Reset all shortcuts" })).toBeDisabled();

  // Command menu shows updated bindings and hands focus cleanly to a dialog command.
  await bind(page, "Keyboard shortcuts", "F6");
  await page.reload();
  await change(page, "Search").focus();
  await page.keyboard.press("Control+Shift+p");
  const palette = page.getByRole("combobox");
  await expect(palette).toBeVisible();
  await palette.fill(">Keyboard shortcuts");
  const item = page.getByRole("option", { name: /Keyboard shortcuts/ });
  await expect(item).toContainText(/f6/i);
  await item.click();
  const keysDialog = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(keysDialog).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => !!document.activeElement?.closest('[role="dialog"]')))
    .toBe(true);
  await page.keyboard.press("Escape");
  await expect(keysDialog).toHaveCount(0);
  await expect(change(page, "Search")).toBeFocused();
});

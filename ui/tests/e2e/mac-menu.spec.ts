import type { Page } from "@playwright/test";
import type { Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

// Synthetic native bridge. No native app or update service is used.
async function shell(page: Page, enabled = true, label = "main-27", platform = "MacIntel") {
  const install = ({ enabled, label, platform }: { enabled: boolean; label: string; platform: string }) => {
    window.addEventListener("test-focus", (event) => {
      const focused = (event as CustomEvent<boolean>).detail;
      document.hasFocus = () => focused;
      sessionStorage.removeItem("menu-availability");
      window.dispatchEvent(new Event(focused ? "focus" : "blur"));
    });
    Object.defineProperty(navigator, "platform", { value: platform });
    const callbacks = new Set<(e: { payload: unknown }) => void>();
    Object.assign(window, {
      __TAURI__: {
        webview: { getCurrentWebview: () => ({ label }) },
        event: {
          listen: async (
            name: string,
            callback: (e: { payload: unknown }) => void,
            target?: { target: string },
          ) => {
            if (name !== "app-menu" || target?.target !== label) return () => {};
            callbacks.add(callback);
            return () => callbacks.delete(callback);
          },
        },
        core: {
          invoke: async (name: string, args: { available?: Record<string, boolean>; action?: string }) => {
            if (name === "desktop_menu") {
              sessionStorage.setItem("menu-availability", JSON.stringify(args.available));
              return;
            }
            if (name !== "desktop_update") throw Error("unsupported");
            if (args.action !== "status")
              sessionStorage.setItem("checks", (sessionStorage.getItem("checks") ?? "") + "|" + args.action);
            return {
              current: "1.0.0",
              enabled,
              available: args.action === "check" ? "1.2.3" : null,
              prepared: null,
              restart_later: false,
            };
          },
        },
      },
    });
    window.addEventListener("test-menu", (event) => {
      callbacks.forEach((fn) => fn({ payload: (event as CustomEvent).detail }));
    });
  };
  await page.addInitScript(install, { enabled, label, platform });
}

const click = (page: Page, detail: string) =>
  page.evaluate((detail) => window.dispatchEvent(new CustomEvent("test-menu", { detail })), detail);
const state = (page: Page) =>
  page.evaluate(() => JSON.parse(sessionStorage.getItem("menu-availability") ?? "{}"));
const checks = (page: Page) => page.evaluate(() => sessionStorage.getItem("checks"));

test("the Mac menu follows this window, protects zoom and Settings, and checks only on a direct request", async ({
  page,
  app,
}) => {
  await shell(page);
  await app.open(page, "/", await app.workspace("Private account"));
  await expect
    .poll(() => state(page))
    .toMatchObject({
      desk: true,
      new_chat: true,
      stop_agents: true,
      back: false,
      forward: false,
      larger: true,
      smaller: true,
      reset: true,
    });
  await click(page, "mac-stop-agents");
  await expect(page.getByText("Nothing is running", { exact: true })).toBeVisible();
  await click(page, "mac-chat");
  await expect(page).toHaveURL(/\/chat\/new$/);
  const message = page.locator("textarea[data-message]").first();
  await message.fill("A private draft");
  await click(page, "mac-settings");
  await expect(page).toHaveURL(/\/settings$/);
  await click(page, "mac-back");
  await expect(message).toHaveValue("A private draft");
  await expect.poll(() => state(page)).toMatchObject({ forward: true });
  await click(page, "mac-forward");
  await expect(page).toHaveURL(/\/settings$/);
  await click(page, "mac-keys");
  await expect(page.getByRole("dialog", { name: "Keyboard shortcuts" })).toBeVisible();
  await click(page, "mac-updates");
  await expect(page).toHaveURL(/\/settings$/);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await page.getByRole("link", { name: "Shortcuts", exact: true }).click();
  await expect(
    page.getByRole("button", { name: "Change the shortcut for Settings", exact: true }),
  ).toHaveCount(0);
  const change = page.getByRole("button", { name: "Change the shortcut for Search", exact: true });
  await change.click();
  await expect.poll(() => state(page)).toMatchObject({ larger: false, smaller: false, reset: false });
  await click(page, "mac-stop-agents");
  await expect(change).toHaveAttribute("aria-pressed", "true");
  await change.press("Meta+-");
  await expect(page.getByRole("alert")).toContainText("Zoom");
  await change.press("Escape");
  await expect.poll(() => state(page)).toMatchObject({ larger: true, smaller: true, reset: true });
  await click(page, "mac-home");
  await expect(page).toHaveURL(app.url + "/");
  await page.keyboard.press("Meta+-");
  await expect(page).toHaveURL(app.url + "/");
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Agents" }).focus();
  await page.keyboard.press("Meta+,");
  await expect(page).toHaveURL(/\/settings$/);
  expect(await checks(page)).toBeNull();
  await click(page, "mac-updates");
  await expect(page.getByText("Version 1.2.3 is available.")).toBeInViewport();
  const updates = page.getByRole("group", { name: "App updates" });
  await expect(updates).toBeFocused();
  await click(page, "mac-updates");
  await expect(updates).toBeFocused();
  expect(await checks(page)).toEqual("|check");
  await page.reload();
  await expect(page.getByRole("button", { name: "Check for updates" })).toBeVisible();
  expect(await checks(page)).toEqual("|check");
});

test("a view-only login cannot create chats and a manual release never checks", async ({ app, page }) => {
  const ws = await app.workspace("View only");
  const token = await viewerToken(app, ws);
  await shell(page, false);
  await page.goto(app.url + "/#token=" + token);
  await expect.poll(() => state(page)).toMatchObject({ desk: true, new_chat: false, stop_agents: false });
  await click(page, "mac-chat");
  await click(page, "mac-stop-agents");
  await click(page, "https://other.example/");
  await expect(page).toHaveURL(app.url + "/");
  await expect(page.getByText("Nothing is running", { exact: true })).toHaveCount(0);
  await click(page, "mac-updates");
  await expect(page.getByText("This build uses manual updates.")).toBeInViewport();
  expect(await checks(page)).toBeNull();
});

async function viewerToken(app: Stage, ws: string) {
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Test viewer" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  return ok.token;
}

test("Mac menu follows focus between independent desks and drops delayed events after blur or close", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Workshop");
  await shell(page, true, "main");
  await app.open(page, "/", ws);
  await expect.poll(() => state(page)).toMatchObject({ new_chat: true });
  await click(page, "mac-chat");
  const draft = page.locator("textarea[data-message]").first();
  await draft.fill("Owner draft");

  // Isolate the viewer login from the owner's storage. Only the native focus
  // notifications and label-targeted event delivery are simulated.
  const viewer = await browser.newPage();
  try {
    await shell(viewer, true, "main-2");
    await viewer.goto(app.url + "/#token=" + (await viewerToken(app, ws)));
    await expect.poll(() => state(viewer)).toMatchObject({ desk: true, new_chat: false, stop_agents: false });
    let focused: Page;
    const command = (id: string) => click(focused, id);
    const focus = async (target: Page) => {
      focused = target;
      for (const desk of [page, viewer]) {
        if (!desk.isClosed())
          await desk.evaluate(
            (detail) => window.dispatchEvent(new CustomEvent("test-focus", { detail })),
            desk === target,
          );
      }
    };
    await focus(viewer);
    await expect.poll(() => state(viewer)).toMatchObject({ new_chat: false });
    // A label-targeted callback queued before focus changed arrives late.
    await click(page, "mac-settings");
    await command("mac-chat");
    await command("mac-stop-agents");
    await expect(viewer).toHaveURL(app.url + "/");
    await command("mac-settings");
    await expect(viewer).toHaveURL(/\/settings$/);
    await expect(draft).toHaveValue("Owner draft");
    await focus(page);
    await expect.poll(() => state(page)).toMatchObject({ new_chat: true, stop_agents: true });
    await command("mac-settings");
    await expect(page).toHaveURL(/\/settings$/);
    await click(viewer, "mac-back");
    await command("mac-back");
    await expect(draft).toHaveValue("Owner draft");
    await expect(viewer).toHaveURL(/\/settings$/);
    await focus(viewer);
    await command("mac-back");
    await expect(viewer).toHaveURL(app.url + "/");
    await viewer.close();
    // Closing the active desk does not authorize a fallback to another one.
    await click(page, "mac-updates");
    await focus(page);
    await expect.poll(() => state(page)).toMatchObject({ new_chat: true, forward: true });
    await expect(draft).toHaveValue("Owner draft");
    expect(await checks(page)).toBeNull();
    await command("mac-forward");
    await expect(page).toHaveURL(/\/settings$/);
  } finally {
    if (!viewer.isClosed()) await viewer.close();
  }
});

test("Windows menu edits only the focused draft and routes settings through the active desk", async ({
  page,
  app,
}) => {
  await shell(page, true, "main", "Win32");
  await app.open(page, "/", await app.workspace("Test desk"));
  await expect.poll(() => state(page)).toMatchObject({ desk: true, new_chat: true });
  await click(page, "mac-chat");
  const field = page.locator("textarea[data-message]").first();
  await field.focus();
  await page.keyboard.insertText("Review this order");
  await click(page, "win-undo");
  await expect(field).toHaveValue("");
  await click(page, "win-redo");
  await expect(field).toHaveValue("Review this order");
  await click(page, "mac-settings");
  await expect(page).toHaveURL(/\/settings$/);
  await click(page, "mac-back");
  await expect(field).toHaveValue("Review this order");
});

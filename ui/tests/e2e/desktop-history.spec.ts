import type { Page } from "@playwright/test";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

const desktop = "http://tauri.localhost";
const outside = "http://outside.invalid/";

test.use({ serviceWorkers: "block", viewport: { width: 1360, height: 900 } });

test.beforeEach(async ({ app, page, context }) => {
  const ws = await app.workspace("Paper Studio");
  await app.call("files.mkdir", { path: "Projects" }, ws);
  await app.call("files.mkdir", { path: "Projects/Invoices" }, ws);
  await desktopComputers(page, app, ws, []);
  await context.route(outside, (route) =>
    route.fulfill({
      contentType: "text/html",
      body: `<h1>Outside Chausar</h1><a href="${desktop}/files">Open Chausar Files</a>`,
    }),
  );
  await context.addInitScript(
    ({ desktop, ws, server }) => {
      if (location.origin !== desktop) return;
      window.__TAURI__ = {};
      if (!localStorage.getItem("chausar.prefs"))
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "en", lookedAround: [ws, server] }));
    },
    { desktop, ws, server: app.url },
  );
});

const historyButton = (page: Page, name: "Back" | "Forward") =>
  page.getByRole("navigation", { name: "Main", exact: true }).getByRole("button", { name, exact: true });
const folderRow = (page: Page, name: string) =>
  page.locator("[data-rows]").getByRole("button", { name, exact: true });
const folderCrumb = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Folder", exact: true }).getByRole("button", { name, exact: true });
const settingsLink = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Settings", exact: true }).getByRole("link", { name, exact: true });

async function sideButton(page: Page, button: 3 | 4) {
  await page.bringToFront();
  const main = page.getByRole("main");
  await main.focus();
  return main.evaluate((target, button) => {
    const init = { button, bubbles: true, cancelable: true, composed: true };
    const claimed = !target.dispatchEvent(new MouseEvent("mousedown", { ...init, buttons: 1 << button }));
    target.dispatchEvent(new MouseEvent("mouseup", init));
    target.dispatchEvent(new MouseEvent("auxclick", init));
    return claimed;
  }, button);
}

test("two desktop windows keep independent back and forward history across a reload", async ({
  page,
  context,
}) => {
  await page.goto(`${desktop}/files`);
  await folderRow(page, "Projects").click();
  await folderRow(page, "Invoices").click();
  await expect(folderCrumb(page, "Invoices")).toHaveAttribute("aria-current", "page");

  const other = await context.newPage();
  await other.goto(`${desktop}/settings/this-device`);
  await expect(settingsLink(other, "This device")).toHaveAttribute("aria-current", "page");
  await expect(historyButton(other, "Back")).toBeDisabled();
  await settingsLink(other, "Shortcuts").click();
  await expect(settingsLink(other, "Shortcuts")).toHaveAttribute("aria-current", "page");

  expect(await sideButton(page, 3)).toBe(true);
  await expect(page).toHaveURL(`${desktop}/files?path=Projects`);
  await expect(folderCrumb(page, "Projects")).toHaveAttribute("aria-current", "page");
  await expect(settingsLink(other, "Shortcuts")).toHaveAttribute("aria-current", "page");
  await historyButton(other, "Back").click();
  await expect(settingsLink(other, "This device")).toHaveAttribute("aria-current", "page");

  await page.reload();
  await expect(folderRow(page, "Invoices")).toBeVisible();
  expect(await sideButton(page, 3)).toBe(true);
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(folderRow(page, "Projects")).toBeVisible();
  expect(await sideButton(page, 4)).toBe(true);
  await expect(folderCrumb(page, "Projects")).toHaveAttribute("aria-current", "page");

  await historyButton(other, "Forward").click();
  await expect(other).toHaveURL(`${desktop}/settings/shortcuts`);
  await expect(settingsLink(other, "Shortcuts")).toHaveAttribute("aria-current", "page");
  await expect(historyButton(page, "Forward")).toBeEnabled();
  expect(await sideButton(page, 4)).toBe(true);
  await expect(page).toHaveURL(`${desktop}/files?path=Projects%2FInvoices`);
  await expect(folderCrumb(page, "Invoices")).toHaveAttribute("aria-current", "page");
});

test("a desktop back gesture stops before the preceding external origin", async ({ page }) => {
  await page.goto(outside);
  await expect(page.getByRole("heading", { name: "Outside Chausar" })).toBeVisible();
  await page.getByRole("link", { name: "Open Chausar Files" }).click();
  await expect(page).toHaveURL(`${desktop}/files`);
  await folderRow(page, "Projects").click();
  await expect(folderCrumb(page, "Projects")).toHaveAttribute("aria-current", "page");

  // Count requests synchronously because the browser commits a traversal later.
  const traversals = await page.evaluateHandle(() => {
    const observed = { back: 0 };
    const back = history.back.bind(history);
    history.back = () => {
      observed.back++;
      back();
    };
    return observed;
  });
  expect(await sideButton(page, 3)).toBe(true);
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(historyButton(page, "Back")).toBeDisabled();
  expect(await traversals.jsonValue()).toEqual({ back: 1 });

  expect(await sideButton(page, 3)).toBe(true);
  expect(await traversals.jsonValue()).toEqual({ back: 1 });
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(folderRow(page, "Projects")).toBeVisible();

  // The fixture really has a reachable cross-origin entry behind the desktop.
  await page.goBack();
  await expect(page).toHaveURL(outside);
  await expect(page.getByRole("heading", { name: "Outside Chausar" })).toBeVisible();
});

import type { Locator, Page } from "@playwright/test";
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
      body: `<h1>Outside Chausar</h1><a href="${desktop}/files">Open Chausar Files</a><a href="${desktop}/chat/new">Open chat</a>`,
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

const mainNav = (page: Page) => page.getByRole("navigation", { name: "Main", exact: true });
const historyButton = (page: Page, name: "Back" | "Forward") =>
  mainNav(page).getByRole("button", { name, exact: true });
const folderRow = (page: Page, name: string) =>
  page.locator("[data-rows]").getByRole("button", { name, exact: true });
const folderCrumb = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Folder", exact: true }).getByRole("button", { name, exact: true });
const settingsLink = (page: Page, name: string) =>
  page.getByRole("navigation", { name: "Settings", exact: true }).getByRole("link", { name, exact: true });

// Playwright's keyboard and mouse helpers don't expose these keys or buttons.
// Use Chromium's input pipeline so an unhandled side button really can navigate.
async function gesture(
  page: Page,
  input: "BrowserBack" | "BrowserForward" | "back" | "forward",
  target?: Locator,
) {
  await page.bringToFront();
  await (target ?? page.getByRole("main")).focus();
  const mouse = input === "back" || input === "forward";
  const phases = mouse ? ["mousedown", "mouseup", "auxclick"] : ["keydown", "keyup"];
  const seen = await page.evaluateHandle(
    ({ phases, input }) => {
      const events: string[] = [];
      for (const type of phases) {
        window.addEventListener(
          type,
          (event) => {
            const matches =
              event instanceof KeyboardEvent
                ? event.key === input
                : event instanceof MouseEvent && event.button === (input === "back" ? 3 : 4);
            if (matches && event.isTrusted) events.push(event.defaultPrevented ? type : "unhandled " + type);
          },
          { once: true },
        );
      }
      return events;
    },
    { phases, input },
  );
  const session = await page.context().newCDPSession(page);
  try {
    if (mouse) {
      // Keep the pointer on a stable element when the destination replaces the screen.
      const bounds = await (target ?? mainNav(page)).boundingBox();
      if (!bounds) throw new Error("The side button needs a visible target");
      for (const type of ["mousePressed", "mouseReleased"] as const)
        await session.send("Input.dispatchMouseEvent", {
          type,
          x: bounds.x + 8,
          y: bounds.y + 8,
          button: input,
          buttons: type === "mouseReleased" ? 0 : input === "back" ? 8 : 16,
          clickCount: 1,
        });
    } else {
      for (const type of ["rawKeyDown", "keyUp"] as const)
        await session.send("Input.dispatchKeyEvent", {
          type,
          key: input,
          code: input,
          windowsVirtualKeyCode: input === "BrowserBack" ? 166 : 167,
        });
    }
    expect(await seen.jsonValue()).toEqual(phases);
  } finally {
    await seen.dispose();
    await session.detach();
  }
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

  await gesture(page, "back");
  await expect(page).toHaveURL(`${desktop}/files?path=Projects`);
  await expect(folderCrumb(page, "Projects")).toHaveAttribute("aria-current", "page");
  await expect(settingsLink(other, "Shortcuts")).toHaveAttribute("aria-current", "page");
  await gesture(other, "BrowserBack");
  await expect(settingsLink(other, "This device")).toHaveAttribute("aria-current", "page");

  await page.reload();
  await expect(folderRow(page, "Invoices")).toBeVisible();
  await gesture(page, "BrowserBack");
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(folderRow(page, "Projects")).toBeVisible();
  await gesture(page, "BrowserForward");
  await expect(folderCrumb(page, "Projects")).toHaveAttribute("aria-current", "page");

  await gesture(other, "BrowserForward");
  await expect(other).toHaveURL(`${desktop}/settings/shortcuts`);
  await expect(settingsLink(other, "Shortcuts")).toHaveAttribute("aria-current", "page");
  await expect(historyButton(page, "Forward")).toBeEnabled();
  await gesture(page, "forward");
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
  await gesture(page, "back");
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(historyButton(page, "Back")).toBeDisabled();
  expect(await traversals.jsonValue()).toEqual({ back: 1 });

  await gesture(page, "BrowserBack");
  await gesture(page, "back");
  expect(await traversals.jsonValue()).toEqual({ back: 1 });
  await expect(page).toHaveURL(`${desktop}/files`);
  await expect(folderRow(page, "Projects")).toBeVisible();

  // The fixture really has a reachable cross-origin entry behind the desktop.
  await page.goBack();
  await expect(page).toHaveURL(outside);
  await expect(page.getByRole("heading", { name: "Outside Chausar" })).toBeVisible();
});

test("desktop navigation leaves an active draft and its editing shortcuts alone", async ({ page, app }) => {
  await page.goto(outside);
  await page.getByRole("link", { name: "Open chat" }).click();
  const draft = page.getByRole("textbox", { name: /Message Chausar/ });
  const text = "मीरा की कीमत ₹4500";
  await draft.fill(text);
  await expect(historyButton(page, "Back")).toBeDisabled();
  await gesture(page, "back", draft);
  await expect(page).toHaveURL(`${desktop}/chat/new`);
  await mainNav(page).getByRole("link", { name: "Money", exact: true }).click();
  await expect(page).toHaveURL(/\/money/);
  await gesture(page, "BrowserBack");
  await expect(draft).toHaveValue(text);
  await expect(historyButton(page, "Forward")).toBeEnabled();
  for (const input of ["BrowserBack", "BrowserForward", "forward", "back"] as const) {
    await gesture(page, input, draft);
    await expect(draft).toBeFocused();
    await expect(draft).toHaveValue(text);
  }
  await draft.press("ControlOrMeta+a");
  await draft.press("ArrowRight");
  await draft.pressSequentially(" today");
  await expect(draft).toHaveValue(text + " today");
  await gesture(page, "forward");
  await expect(page).toHaveURL(/\/money/);
  await page.reload();
  await expect(historyButton(page, "Back")).toBeEnabled();
  await gesture(page, "back");
  await expect(draft).toHaveValue(text + " today");
  expect(app.ai.seen).toHaveLength(0);
});

for (const navigation of [true, false]) {
  test(`desktop forward stops at a replaced branch after reload (Navigation API ${navigation ? "on" : "off"})`, async ({
    page,
  }) => {
    if (!navigation)
      await page.addInitScript(() => Object.defineProperty(window, "navigation", { value: undefined }));
    await page.goto(`${desktop}/files`);
    await folderRow(page, "Projects").click();
    await folderRow(page, "Invoices").click();
    await expect(folderCrumb(page, "Invoices")).toHaveAttribute("aria-current", "page");
    await historyButton(page, "Back").click();
    await expect(folderRow(page, "Invoices")).toBeVisible();
    await page.reload();
    await expect(historyButton(page, "Forward")).toBeEnabled();
    await gesture(page, "BrowserForward");
    await expect(folderCrumb(page, "Invoices")).toHaveAttribute("aria-current", "page");
    await gesture(page, "back");
    await expect(folderRow(page, "Invoices")).toBeVisible();

    // A new document discards Invoices, but session storage still remembers its depth.
    await page.goto(outside);
    await page.goBack();
    await expect(folderRow(page, "Invoices")).toBeVisible();
    await expect(historyButton(page, "Forward")).toBeDisabled();
    await page.reload();
    await expect(folderRow(page, "Invoices")).toBeVisible();
    expect(await page.evaluate(() => Boolean(window.navigation))).toBe(navigation);
    await expect(historyButton(page, "Forward")).toBeDisabled();
    await gesture(page, "BrowserForward");
    await gesture(page, "forward");
    await expect(page).toHaveURL(`${desktop}/files?path=Projects`);
    await historyButton(page, "Back").click();
    await expect(folderRow(page, "Projects")).toBeVisible();
    await page.reload();
    await expect(historyButton(page, "Forward")).toBeEnabled();
    await historyButton(page, "Forward").click();
    await expect(folderRow(page, "Invoices")).toBeVisible();
    await expect(historyButton(page, "Forward")).toBeDisabled();
    await page.goForward();
    await expect(page).toHaveURL(outside);
  });
}

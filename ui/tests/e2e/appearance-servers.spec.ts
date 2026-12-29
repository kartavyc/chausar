import type { Page } from "@playwright/test";
import { desktopComputers, linkComputer } from "./computers";
import { expect, KEYS, test } from "./fixtures";

const desktop = "http://tauri.localhost";
const openDevice = async (page: Page) => {
  await page
    .getByRole("navigation", { name: "Main", exact: true })
    .getByRole("link", { name: "Settings", exact: true })
    .click();
  await page
    .getByRole("navigation", { name: "Settings", exact: true })
    .getByRole("link", { name: "This device", exact: true })
    .click();
};

test("the desktop keeps light and dark apart for each computer and matches its frame", async ({
  app,
  second,
  page,
}) => {
  const ws = await app.workspace("Day studio");
  await second.workspace("Night studio");
  const host = new URL(second.url).host;
  await desktopComputers(page, app, ws, [{ id: host, name: host, url: second.url, token: second.token }]);
  await page.setViewportSize({ width: 1440, height: 960 });
  await page.context().addInitScript(
    (seen) => {
      if (location.origin !== "http://tauri.localhost") return;
      // Settings from before choices were separate.
      if (!localStorage.getItem("chausar.prefs"))
        localStorage.setItem(
          "chausar.prefs",
          JSON.stringify({ theme: "dark", language: "en", sidebar: "open", lookedAround: seen }),
        );
      // One frame for the whole app, as on macOS.
      const setTheme = async (theme: string | null) => localStorage.setItem("test.frame", String(theme));
      Object.assign(window, { __TAURI__: { window: { getCurrentWindow: () => ({ setTheme }) } } });
    },
    [ws, app.url, second.url],
  );
  const frame = (at: Page) => at.evaluate(() => localStorage.getItem("test.frame"));
  const choice = (at: Page, name: string) =>
    at.locator("#setting-appearance").getByRole("radio", { name, exact: true });

  await page.goto(desktop + "/settings/this-device");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect(choice(page, "Dark")).toBeChecked();
  await expect(page.getByText("Each connected computer keeps its own choice.")).toBeVisible();
  await expect.poll(() => frame(page)).toBe("dark");

  // The computer rail moves this window only.
  await page
    .getByRole("navigation", { name: "Computers", exact: true })
    .getByRole("button", { name: new RegExp(`^${host.replaceAll(".", "\\.")}(,|$)`) })
    .click();
  await openDevice(page);
  await expect(choice(page, "Dark")).toBeChecked();
  await choice(page, "Light").click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expect.poll(() => frame(page)).toBe("light");

  // A second window opens on this computer. The two disagree, so the frame follows the computer.
  const other = await page.context().newPage();
  await other.goto(desktop + "/settings/this-device");
  await expect(choice(other, "Dark")).toBeChecked();
  await expect(other.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect.poll(() => frame(other)).toBe("null");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");

  await other.close();
  await expect
    .poll(async () => {
      await page.evaluate(() => window.dispatchEvent(new Event("focus")));
      return frame(page);
    })
    .toBe("light");

  const saved = await page.evaluate(() => localStorage.getItem("chausar.prefs")!);
  expect(JSON.parse(saved)).toMatchObject({ theme: "dark", themes: { [second.url]: "light" } });
  expect(saved).not.toContain(app.token);
  expect(saved).not.toContain(second.token);

  // A reload opens this computer again, still dark.
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect.poll(() => frame(page)).toBe("dark");
});

test("two desktop windows keep and share each computer's appearance", async ({
  app: own,
  second: remote,
  page: first,
}) => {
  const ws = await own.workspace("Printing");
  await remote.call("providers.connect", { id: "openai", key: KEYS.good });
  await remote.workspace("Studio");
  const host = new URL(remote.url).host;
  await desktopComputers(first, own, ws, [{ id: host, name: host, url: remote.url, token: remote.token }]);
  const second = await first.context().newPage();
  const choice = (page: Page, name: string) =>
    page.locator("#setting-appearance").getByRole("radio", { name, exact: true });
  const select = async (page: Page) => {
    await page
      .getByRole("navigation", { name: "Computers", exact: true })
      .getByRole("button", { name: new RegExp(`^${host.replaceAll(".", "\\.")}(,|$)`) })
      .click();
    await openDevice(page);
  };
  const reopenLocal = async (page: Page) => {
    // A remote Settings visit loses its in-memory authorization on reload.
    await expect(page.getByRole("alert")).toHaveText("Choose a computer, then reopen Settings.");
    await page.getByRole("button", { name: "Go to Home", exact: true }).click();
    await openDevice(page);
  };
  try {
    await first.goto(desktop + "/settings/this-device");
    await second.goto(desktop + "/settings/this-device");
    await expect(choice(first, "Same as computer")).toBeChecked();
    await choice(first, "Dark").click();
    await expect(choice(second, "Dark")).toBeChecked();
    await first.getByLabel("Logo colour").fill("#a020c0");
    await expect(second.getByLabel("Logo colour")).toHaveValue("#a020c0");
    await select(second);
    await expect(second.getByLabel("Logo colour")).toHaveValue("#2fb67c");
    await second.getByLabel("Logo colour").fill("#0055aa");
    await second.getByLabel("Chat background", { exact: true }).fill("#eefaff");
    await second.getByRole("radio", { name: "Outline", exact: true }).click();
    await expect(first.getByLabel("Logo colour")).toHaveValue("#a020c0");
    await expect(first.locator("html")).not.toHaveAttribute("data-bubbles", "outline");
    await expect(choice(second, "Same as computer")).toBeChecked();
    await choice(second, "Light").click();
    await expect(first.locator("html")).toHaveAttribute("data-theme", "dark");
    await expect(second.locator("html")).toHaveAttribute("data-theme", "light");
    await select(first);
    await expect(choice(first, "Light")).toBeChecked();
    await expect(first.getByLabel("Logo colour")).toHaveValue("#0055aa");
    await expect(first.locator("html")).toHaveAttribute("data-bubbles", "outline");
    await choice(first, "Dark").click();
    await expect(choice(second, "Dark")).toBeChecked();
    await expect(second.locator("html")).toHaveAttribute("data-theme", "dark");
    await choice(second, "Light").click();
    await expect(choice(first, "Light")).toBeChecked();
    const saved = await first.evaluate(() => localStorage.getItem("chausar.prefs")!);
    expect(JSON.parse(saved).themes).toEqual({ "this-computer": "dark", [remote.url]: "light" });
    expect(saved).not.toContain(own.token);
    expect(saved).not.toContain(remote.token);
    await first.reload();
    await expect(first.locator("html")).toHaveAttribute("data-theme", "dark");
    await reopenLocal(first);
    await expect(choice(first, "Dark")).toBeChecked();
    await expect(first.getByLabel("Logo colour")).toHaveValue("#a020c0");
    await select(first);
    await expect(choice(first, "Light")).toBeChecked();
    await expect(first.getByLabel("Chat background", { exact: true })).toHaveValue("#eefaff");
    await expect(first.locator("html")).toHaveAttribute("data-bubbles", "outline");
    await second.evaluate((url) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs")!);
      delete prefs.themes[url];
      localStorage.setItem("chausar.prefs", JSON.stringify(prefs));
    }, remote.url);
    await expect(choice(first, "Same as computer")).toBeChecked();
    expect(JSON.parse((await first.evaluate(() => localStorage.getItem("chausar.prefs")))!).themes).toEqual({
      "this-computer": "dark",
    });
    await second.evaluate(() => localStorage.removeItem("chausar.prefs"));
    await expect(choice(first, "Same as computer")).toBeChecked();
    await expect(first.locator("html")).toHaveAttribute("data-theme", "light");
    await second.reload();
    await expect(second.locator("html")).toHaveAttribute("data-theme", "light");
    await reopenLocal(second);
    await expect(choice(second, "Same as computer")).toBeChecked();
  } finally {
    await second.close();
  }
});

test("a paired login paints its server's choice before the app starts and follows system changes", async ({
  page,
  app,
  second,
}) => {
  const desk = await app.workspace("Print desk");
  const studio = await second.workspace("Design studio");
  const paired = await linkComputer(second, studio, "member");
  const login = { key: crypto.randomUUID(), number: 1 };
  const saved = { ...paired, login };
  await desktopComputers(page, app, desk, [saved]);
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto(desktop + "/settings/this-device");
  const root = page.locator("html");
  const appearance = page.locator("#setting-appearance");
  await appearance.getByRole("radio", { name: "Dark", exact: true }).click();
  await page.getByRole("button", { name: /^Workspace: / }).click();
  await page.getByRole("menuitem", { name: "Server", exact: true }).press("ArrowRight");
  const label = "Login 1 · " + paired.id;
  await page.getByRole("menuitemcheckbox", { name: label, exact: true }).click();
  await expect(page.getByText(label, { exact: true })).toBeVisible();
  await openDevice(page);
  await appearance.getByRole("radio", { name: "Light", exact: true }).click();
  await expect(root).toHaveAttribute("data-theme", "light");
  await page.emulateMedia({ colorScheme: "dark" });

  // The parser finishes before deferred modules (including React) execute.
  await page.addInitScript(() => {
    document.addEventListener("readystatechange", () => {
      if (document.readyState === "interactive")
        document.documentElement.dataset.firstTheme = document.documentElement.dataset.theme;
    });
  });
  await page.goto(desktop + "/");
  await expect(root).toHaveAttribute("data-first-theme", "light");
  await expect(page.getByText(label, { exact: true })).toBeVisible();
  await expect(root).toHaveAttribute("data-theme", "light");
  await openDevice(page);
  await appearance.getByRole("radio", { name: "Same as computer" }).click();
  await expect(root).toHaveAttribute("data-theme", "dark");
  await page.reload();
  await expect(page.getByText(label, { exact: true })).toBeVisible();
  await page.emulateMedia({ colorScheme: "light" });
  await expect(root).toHaveAttribute("data-theme", "light");
  const prefs = await page.evaluate(() => localStorage.getItem("chausar.prefs")!);
  expect(JSON.parse(prefs).themes).toEqual({ "this-computer": "dark", [second.url]: "system" });
  for (const value of [app.token, paired.token, login.key]) expect(prefs).not.toContain(value);
});

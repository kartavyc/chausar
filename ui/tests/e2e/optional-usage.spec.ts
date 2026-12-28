import { readFileSync } from "node:fs";
import type { Page } from "@playwright/test";
import type { Conversation, Health, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";

test.use({ serviceWorkers: "block" });

const choice = (page: Page) => page.getByRole("switch", { name: /Count visits on this device/ });
const file = async (page: Page, name: string, format: string) => {
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name }).click();
  const result = await download;
  expect(result.suggestedFilename()).toBe(format + ".json");
  return JSON.parse(readFileSync((await result.path())!, "utf8"));
};

function stored(page: Page) {
  return page.evaluate(
    () =>
      new Promise<unknown[]>((resolve, reject) => {
        const open = indexedDB.open("chausar.optional-usage");
        open.onerror = () => reject(open.error);
        open.onsuccess = () => {
          const db = open.result;
          const read = db.transaction("usage").objectStore("usage").getAll();
          read.onsuccess = () => resolve(read.result);
          read.onerror = () => reject(read.error);
          db.close();
        };
      }),
  );
}

test("first start is optional, counts only visits and revocation clears every window", async ({
  fresh,
  page,
  context,
}) => {
  const ws = await fresh.workspace("Private fictional studio");
  const other = await fresh.workspace("Separate workshop");
  const chat = (await fresh.call(
    "conversations.create",
    { title: "Private chat title" },
    ws,
  )) as Conversation;
  const outside: string[] = [];
  await context.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === fresh.url) return route.continue();
    outside.push(url.origin);
    return route.abort();
  });
  await fresh.open(page, "/", ws);
  await expect(choice(page)).toBeEnabled();
  await expect(choice(page)).not.toBeChecked();
  await expect(stored(page)).resolves.toEqual([]);
  await choice(page).click();
  await expect(choice(page)).toBeChecked();
  await page.reload();
  await expect(choice(page)).toBeChecked();
  await page.getByRole("button", { name: "Look around first" }).click();
  await expect(page.getByRole("main").locator("textarea[data-message]").first()).toHaveValue("");
  const initial = { home: 1, chat: 0, files: 0 };
  await expect.poll(() => stored(page)).toEqual([{ enabled: true, ...initial }]);
  await page.goto(fresh.url + "/chat/" + chat.id + "?q=private-search");
  await expect.poll(() => stored(page)).toEqual([{ enabled: true, ...initial, chat: 1 }]);
  await page.goto(fresh.url + "/settings/privacy");
  await expect(choice(page)).toBeChecked();
  const second = await context.newPage();
  await second.addInitScript(
    ([host, id]) => sessionStorage.setItem("chausar.window-workspace." + host, id!),
    [new URL(fresh.url).host, other],
  );
  await second.goto(fresh.url + "/files?folder=private-folder");
  const totals = { home: 1, chat: 1, files: 1 };
  await expect.poll(() => stored(page)).toEqual([{ enabled: true, ...totals }]);
  await expect(page.locator("#setting-usage-counts dd")).toHaveText(["1", "1", "1"]);
  await expect(file(page, "Export anonymous counts", "chausar-usage-1")).resolves.toEqual({
    format: "chausar-usage-1",
    visits: totals,
  });
  await page.getByRole("button", { name: "Delete counts" }).click();
  await expect(page.locator("#setting-usage-counts dd")).toHaveText(["0", "0", "0"]);
  await expect(choice(page)).toBeChecked();
  await second.goto(fresh.url + "/settings/privacy");
  await expect(choice(second)).toBeChecked();
  await second.goto(fresh.url + "/chat/new");
  await expect.poll(() => stored(page)).toEqual([{ enabled: true, home: 0, chat: 1, files: 0 }]);
  await second.goto(fresh.url + "/settings/privacy");
  await expect(choice(second)).toBeChecked();
  await choice(second).click();
  await expect(choice(page)).not.toBeChecked();
  await expect(page.getByRole("button", { name: "Export anonymous counts" })).toHaveCount(0);
  await page.goto(fresh.url + "/");
  await expect(page.getByRole("main").locator("textarea[data-message]").first()).toBeVisible();
  await page.goto(fresh.url + "/settings/privacy");
  await expect(choice(page)).toBeEnabled();
  await expect(choice(page)).not.toBeChecked();
  await expect(stored(page)).resolves.toEqual([]);
  expect(outside).toEqual([]);
});

test("the workspace menu offers a reviewed diagnostics download even when counting is off", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Do not export this name");
  await app.open(page, "/", ws);
  await page.getByRole("button", { name: /Workspace: Do not export this name/ }).click();
  await page.getByRole("menuitem", { name: "Export local workspace data" }).click();
  const archive = page.waitForEvent("download");
  await page.getByRole("button", { name: "Export it" }).click();
  const workspace = await archive;
  expect(workspace.suggestedFilename()).toMatch(/\.chausar$/);
  expect(await workspace.failure()).toBeNull();
  await page.getByRole("button", { name: /Workspace: Do not export this name/ }).click();
  await page.getByRole("menuitem", { name: "Export privacy-safe diagnostics" }).click();
  await expect(page.getByRole("button", { name: "Export diagnostics" })).toHaveCount(0);
  await page.getByRole("button", { name: "Review diagnostics" }).click();
  const health = (await app.call("system.health", {})) as Health;
  await expect(file(page, "Export diagnostics", "chausar-diagnostics-1")).resolves.toEqual({
    format: "chausar-diagnostics-1",
    version: health.version.split("+")[0],
    database_ok: true,
    failed_jobs: !!health.jobs.failed,
  });
  await expect(stored(page)).resolves.toEqual([]);
});

test("Hindi setup can be skipped and Privacy controls fit a phone", async ({ fresh, page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await page.emulateMedia({ colorScheme: "dark" });
  await fresh.open(page);
  await page.getByText("हिन्दी", { exact: true }).click();
  const toggle = page.getByRole("switch", { name: /इस डिवाइस पर उपयोग गिनें/ });
  await expect(toggle).toBeEnabled();
  await expect(toggle).not.toBeChecked();
  await page.getByRole("button", { name: "पहले देख लें" }).click();
  await expect(page.getByRole("main").locator("textarea[data-message]").first()).toHaveValue("");
  await page.goto(fresh.url + "/settings/privacy?show=usage-counts");
  await expect(toggle).toBeEnabled();
  await expect(stored(page)).resolves.toEqual([]);
  await toggle.click();
  await expect(toggle).toBeChecked();
  await page.reload();
  await expect(toggle).toBeChecked();
  await page.getByRole("button", { name: "जाँच रिपोर्ट देखें" }).click();
  await expect(page.getByRole("button", { name: "जाँच रिपोर्ट निर्यात करें" })).toBeVisible();
  await expect(file(page, "गुमनाम गिनती निर्यात करें", "chausar-usage-1")).resolves.toEqual({
    format: "chausar-usage-1",
    visits: { home: 0, chat: 0, files: 0 },
  });
  expect(
    await page.locator("#page-scroll").evaluate((e) => e.scrollWidth - e.clientWidth),
  ).toBeLessThanOrEqual(1);
});

test("a paired member neither contributes to nor sees the owner's reports", async ({ app, page }) => {
  const ws = await app.workspace("Shared shop");
  const { code } = (await app.call("devices.pair_start", {
    name: "Test member",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const paired = await page.request.post(app.url + "/api/pair", { data: { code } });
  expect(paired.ok()).toBe(true);
  const {
    ok: { token },
  } = await paired.json();
  await app.open(page, "/settings/privacy", ws);
  await choice(page).click();
  await expect(choice(page)).toBeChecked();
  await page.goto(app.url + "/settings/this-device#token=" + token);
  await expect(page.getByText("Test member · Member")).toBeVisible();
  await page.goto(app.url + "/files");
  await expect(page.getByRole("main")).toBeVisible();
  await page.goto(app.url + "/settings/privacy");
  await expect(page.getByRole("switch", { name: /Show chat excerpts/ })).toBeVisible();
  await expect(choice(page)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Review diagnostics" })).toHaveCount(0);
  await expect(stored(page)).resolves.toEqual([{ enabled: true, home: 0, chat: 0, files: 0 }]);
});

test("unavailable local storage cannot enable counting or block the first draft", async ({ fresh, page }) => {
  await page.addInitScript(() => {
    const open = IDBFactory.prototype.open;
    IDBFactory.prototype.open = function (name, version) {
      if (name === "chausar.optional-usage") throw new DOMException("Unavailable", "SecurityError");
      return open.call(this, name, version);
    };
  });
  await fresh.open(page);
  await expect(choice(page)).toBeDisabled();
  await expect(page.getByText(/Could not access the counts/)).toBeVisible();
  await page.getByRole("button", { name: "Look around first" }).click();
  await expect(page.getByRole("main").locator("textarea[data-message]").first()).toHaveValue("");
  await page.goto(fresh.url + "/settings/privacy");
  await expect(page.getByText(/Could not access the counts/)).toBeVisible();
  await expect(choice(page)).toBeDisabled();
  await expect(page.getByRole("button", { name: "Export anonymous counts" })).toHaveCount(0);
});

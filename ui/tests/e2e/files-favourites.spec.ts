import type { Locator, Page } from "@playwright/test";
import type { Agent, Me } from "../../src/contracts";
import { computers } from "./computers";
import { test, expect } from "./fixtures";
import { pairMember } from "./pair-member";

const button = (inView: Page | Locator, name: string) => inView.getByRole("button", { name, exact: true });
const library = (page: Page) => page.getByRole("dialog", { name: "Server library" });
const favourites = (page: Page) => library(page).getByRole("region", { name: "Favourites on this device" });
const saved = (page: Page) =>
  page.evaluate(() => Object.entries(localStorage).filter(([key]) => key.startsWith("chausar.library.")));
async function choose(page: Page, name: string) {
  await library(page).getByRole("combobox", { name: "Workspace", exact: true }).press("Enter");
  await page.getByRole("option", { name, exact: true }).press("Enter");
}

test("starred files from two workspaces keep their identity, keyboard controls and group state on this client", async ({
  app,
  page,
  browser,
}) => {
  const here = await app.workspace("North shop");
  const there = await app.workspace("South shop");
  const path = "Bills/April.txt";
  await app.call("files.write", { path, text: "Tea total 112" }, here);
  await app.call("files.write", { path, text: "Coffee total 228" }, there);
  await app.open(page, "/files", here);
  const dialog = library(page);
  const list = favourites(page);
  const show = button(page, "Server library");
  await show.press("Enter");
  await button(dialog, "Bills").press("Enter");
  const file = button(dialog, "April.txt");
  await file.focus();
  await page.keyboard.press("Tab");
  await expect(button(dialog, "Add April.txt to favourites")).toBeFocused();
  await page.keyboard.press("Space");
  await expect(button(list, "North shop")).toHaveAttribute("aria-expanded", "true");
  await choose(page, "South shop");
  await button(dialog, "Bills").click();
  await button(dialog, "Add April.txt to favourites").click();
  await expect(button(list, path)).toHaveCount(2);
  await button(list, "North shop").press("Enter");
  await expect(button(list, "North shop")).toHaveAttribute("aria-expanded", "false");
  await expect(button(list, "North shop")).toBeFocused();
  const stored = JSON.stringify(await saved(page));
  expect(stored).toContain(there);
  for (const text of ["Bills", "April.txt", "shop", "Tea total", "Coffee total", app.url, app.token])
    expect(stored).not.toContain(text);
  await page.reload();
  await show.press("Enter");
  await expect(button(list, "North shop")).toHaveAttribute("aria-expanded", "false");
  await expect(button(list, path)).toHaveCount(1);
  await button(list, path).press("Enter");
  await expect(dialog).toContainText("Coffee total 228");
  await expect(dialog).not.toContainText("Tea total");
  expect(new URL(page.url()).search).toBe("");
  await button(dialog, "Back to library").press("Enter");
  await app.call("files.move", { from: path, to: "Orders/May.txt" }, there);
  await expect(button(list, "Orders/May.txt")).toBeVisible();
  await button(list, "Orders/May.txt").click();
  await expect(dialog).toContainText("Coffee total");
  await app.call("files.remove", { path: "Orders/May.txt" }, there);
  await app.call("files.write", { path: "Orders/May.txt", text: "Different customer" }, there);
  await expect(dialog).not.toContainText(/Coffee total|Different customer|May.txt/);
  await button(dialog, "Back to library").click();
  await expect(list).toContainText("File or folder unavailable");
  await expect(list).not.toContainText(/May.txt|April.txt/);
  await button(list, "Remove unavailable favourite").click();
  await expect(button(list, "South shop")).toHaveCount(0);
  await button(list, "North shop").press("Space");
  await expect(button(list, "North shop")).toBeFocused();
  await button(list, path).click();
  await expect(dialog).toContainText("Tea total 112");
  await page.keyboard.press("Escape");
  await expect(show).toBeFocused();
  const other = await browser.newPage();
  try {
    await app.open(other, "/files", here);
    await button(other, "Server library").click();
    await expect(library(other)).toContainText("Star a file or folder");
    expect(await saved(other)).toHaveLength(0);
  } finally {
    await other.close();
  }
});

test("Hindi on a narrow screen follows a folder move and rename, never a replacement", async ({
  app,
  page,
}) => {
  test.skip(process.platform !== "darwin", "Requires stable directory identities");
  const ws = await app.workspace("नीलम");
  await app.call("files.write", { path: "बिक्री/दाम.txt", text: "सौ रुपये" }, ws);
  await app.call("files.mkdir", { path: "मार्च" }, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 360, height: 760 });
  await app.open(page, "/files", ws);
  await button(page, "बिक्री").focus();
  await button(page, "बिक्री को पसंदीदा में जोड़ें").press("Space");
  await button(page, "बिक्री को फ़ोल्डर में ले जाएँ").press("Enter");
  const dialog = page.getByRole("dialog");
  await button(dialog, "मार्च").press("Enter");
  await expect(button(dialog, "यहाँ ले जाएँ")).toBeEnabled();
  await button(dialog, "यहाँ ले जाएँ").press("Enter");
  await expect(dialog).toHaveCount(0);
  await app.call("files.move", { from: "मार्च", to: "अप्रैल" }, ws);
  await page.reload();
  await button(page, "सर्वर लाइब्रेरी").press("Enter");
  const list = dialog.getByRole("region", { name: "इस डिवाइस पर पसंदीदा" });
  await expect(button(list, "अप्रैल/बिक्री")).toBeVisible();
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await button(list, "अप्रैल/बिक्री").press("Enter");
  await expect(button(dialog, "दाम.txt")).toBeVisible();
  await app.call("files.remove", { path: "अप्रैल/बिक्री" }, ws);
  await app.call("files.write", { path: "अप्रैल/बिक्री/नया.txt", text: "अन्य" }, ws);
  await expect(dialog).not.toContainText(/दाम.txt|नया.txt|अप्रैल\/बिक्री/);
  await button(dialog, "लाइब्रेरी में वापस जाएँ").press("Enter");
  await expect(list).toContainText("फ़ाइल या फ़ोल्डर उपलब्ध नहीं है");
  await expect(list).not.toContainText("बिक्री");
});

test("a paired login starts empty and loses a starred preview and its names on restricted access", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Saffron");
  const agent = (await app.call("agents.create", { name: "Team" }, ws)) as Agent;
  await app.call("files.write", { path: "stock.txt", text: "Blue fabric" }, ws);
  const member = await pairMember(app, ws);
  const me = (await member.call("people.me", {}, ws)) as Me;
  await app.open(page, "/files", ws);
  await button(page, "Server library").click();
  await button(library(page), "Add stock.txt to favourites").click();
  await expect(button(favourites(page), "stock.txt")).toBeVisible();
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/files");
  await button(page, "Server library").click();
  await expect(library(page)).toContainText("Star a file or folder");
  await button(library(page), "Add stock.txt to favourites").click();
  await button(favourites(page), "stock.txt").click();
  await expect(library(page)).toContainText("Blue fabric");
  expect(await saved(page)).toHaveLength(2);
  await app.call("devices.set_agents", {
    id: me.device_id,
    workspace_id: ws,
    agents: { [agent.id]: "view" },
  });
  await expect(page.getByText("Files are unavailable here.")).toBeVisible();
  await expect(library(page)).toHaveCount(0);
  await expect(page.locator("body")).not.toContainText(/stock.txt|Blue fabric/);
});

test("switching computers in the same browser keeps favourites separate", async ({ app, fresh, page }) => {
  const { host, here, there } = await computers(page, app, fresh, "member");
  await app.call("files.write", { path: "local.txt", text: "Local order" }, here);
  await fresh.call("files.write", { path: "remote.txt", text: "Remote order" }, there);
  await page.goto("http://tauri.localhost/files");
  const show = button(page, "Server library");
  await show.click();
  await button(library(page), "Add local.txt to favourites").click();
  await expect(button(favourites(page), "local.txt")).toBeVisible();
  await page.keyboard.press("Escape");
  const rail = page.getByRole("navigation", { name: "Computers", exact: true });
  await button(rail, host).click();
  await expect(button(rail, host)).toHaveAttribute("aria-pressed", "true");
  if ((await button(page, "Tools").getAttribute("aria-expanded")) !== "true")
    await button(page, "Tools").click();
  await page.getByRole("link", { name: "Files", exact: true }).click();
  await show.click();
  await expect(library(page)).toContainText("Star a file or folder");
  await expect(library(page)).not.toContainText("local.txt");
  await button(library(page), "Add remote.txt to favourites").click();
  await button(favourites(page), "remote.txt").click();
  await expect(library(page)).toContainText("Remote order");
  expect(await saved(page)).toHaveLength(2);
  await page.keyboard.press("Escape");
  await button(rail, "This computer").click();
  await expect(button(rail, "This computer")).toHaveAttribute("aria-pressed", "true");
  if ((await button(page, "Tools").getAttribute("aria-expanded")) !== "true")
    await button(page, "Tools").click();
  await page.getByRole("link", { name: "Files", exact: true }).click();
  await show.click();
  await expect(button(favourites(page), "local.txt")).toBeVisible();
  await expect(library(page)).not.toContainText(/remote.txt|Remote order/);
});

test("an agent favourite from search disappears when the agent is hidden", async ({ app, page }) => {
  const ws = await app.workspace("Label shop");
  const agent = (await app.call("agents.create", { name: "Meera" }, ws)) as Agent;
  const path = agent.dir + "/Orders/Labels.txt";
  await app.call("files.write", { path, text: "Green labels" }, ws);
  await app.open(page, "/files", ws);
  const dialog = library(page);
  await button(page, "Server library").click();
  await button(dialog, "Agent files").click();
  await dialog.getByRole("combobox", { name: "Agent", exact: true }).click();
  await page.getByRole("option", { name: /^Meera/ }).click();
  await dialog.getByRole("searchbox", { name: "Filter this folder" }).fill("Labels");
  await button(dialog, "Search subfolders too").click();
  await button(dialog, "Add Labels.txt to favourites").click();
  await button(favourites(page), path).click();
  await expect(dialog).toContainText("Green labels");
  await app.call("agents.update", { id: agent.id, hidden: true }, ws);
  await expect(dialog).toContainText("The file or its access changed");
  await expect(dialog).not.toContainText(/Meera|Labels.txt|Green labels/);
  await button(dialog, "Back to library").click();
  await expect(favourites(page)).toContainText("File or folder unavailable");
  await expect(favourites(page)).not.toContainText(/Meera|Labels.txt/);
});

test("losing the other workspace drops its open favourite and prevents further file reads there", async ({
  app,
  page,
}) => {
  const here = await app.workspace("Fabric counter");
  const there = await app.workspace("Dye room");
  await app.call("files.write", { path: "formula.txt", text: "Four jars of blue" }, there);
  const member = await pairMember(app, here);
  const { device_id } = (await member.call("people.me", {}, here)) as Me;
  await app.call("devices.set_workspaces", { id: device_id, workspaces: [here, there] });
  await page.addInitScript(([host, ws]) => sessionStorage.setItem("chausar.window-workspace." + host, ws), [
    new URL(app.url).host,
    here,
  ] as const);
  const reads: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", ({ payload }) => {
      if (typeof payload === "string" && payload.includes(there) && payload.includes("files."))
        reads.push("read");
    }),
  );
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/files");
  const show = button(page, "Server library");
  await show.click();
  await choose(page, "Dye room");
  await button(library(page), "Add formula.txt to favourites").click();
  await button(favourites(page), "formula.txt").click();
  await expect(library(page)).toContainText("Four jars of blue");
  expect(reads.length).toBeGreaterThan(0);
  await app.call("devices.set_workspaces", { id: device_id, workspaces: [here] });
  await expect(library(page)).toHaveCount(0);
  await expect(show).toBeVisible();
  reads.length = 0;
  await show.click();
  await expect(library(page)).toContainText("Star a file or folder");
  await expect(library(page)).not.toContainText(/formula.txt|Four jars|Dye room/);
  await library(page).getByRole("combobox", { name: "Workspace", exact: true }).click();
  await expect(page.getByRole("option")).toHaveCount(1);
  await expect(page.getByRole("option", { name: "Fabric counter" })).toBeVisible();
  expect(reads).toEqual([]);
});

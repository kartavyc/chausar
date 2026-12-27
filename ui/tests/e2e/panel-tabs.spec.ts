import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import type { Task, Conversation, Message } from "../../src/contracts";
const detail = (page: Page) => page.getByRole("complementary", { name: "Details" });
const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const keep = (page: Page) => page.getByRole("button", { name: "Keep this tab", exact: true });
const close = (page: Page) => page.getByRole("button", { name: "Close panel", exact: true });

test("keep related tasks, reorder them and close just the active layer", async ({ page, app }, info) => {
  const ws = await app.workspace("Order desk");
  const titles = ["Verify sizes", "Print labels", "Arrange pickup"];
  const created = [] as Task[];
  for (const title of titles) created.push((await app.call("tasks.create", { title }, ws)) as Task);
  await page.setViewportSize({ width: 1310, height: 850 });
  await app.open(page, "/work", ws);
  const main = page.getByRole("main");
  for (const title of titles) {
    await main.getByRole("button", { name: title, exact: true }).click();
    await expect(detail(page).getByRole("heading", { name: title })).toBeVisible();
    await keep(page).press("Enter");
    await expect(tab(page, title)).toHaveAttribute("aria-selected", "true");
  }
  const tabs = page.getByRole("tablist", { name: "Side tabs" });
  const names = () => tabs.getByRole("tab").allTextContents();
  expect(await names()).toEqual(titles);
  await page.screenshot({ path: info.outputPath("related.png") });
  await tab(page, titles[2]!).press("Home");
  await expect(page).toHaveURL(new RegExp(created[0]!.id));
  await tab(page, titles[0]!).press("Shift+ArrowRight");
  expect(await names()).toEqual([titles[1], titles[0], titles[2]]);
  await expect(tab(page, titles[0]!)).toBeFocused();
  await tab(page, titles[0]!).dragTo(tab(page, titles[1]!));
  await expect.poll(names).toEqual(titles);
  await expect(tab(page, titles[0]!)).toHaveAttribute("aria-selected", "true");
  await main.getByRole("button", { name: titles[1]!, exact: true }).click();
  await expect(tabs.getByRole("tab")).toHaveCount(3);
  const more = page.getByRole("button", { name: "Side tab options" });
  await more.click();
  await expect(page.getByRole("menuitem", { name: "Close other tabs" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("menuitem", { name: "Close other tabs" })).toHaveCount(0);
  await expect(tab(page, titles[1]!)).toHaveAttribute("aria-selected", "true");
  await detail(page).getByRole("button", { name: "Mark as done" }).click();
  const form = page.getByRole("dialog", { name: "Mark as done" });
  await form.getByLabel("Result").fill("Still working");
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  await expect(tab(page, titles[1]!)).toHaveAttribute("aria-selected", "true");
  await close(page).click();
  await expect(tab(page, titles[1]!)).toHaveCount(0);
  await expect(tab(page, titles[0]!)).toHaveAttribute("aria-selected", "true");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
  await expect(tabs.getByRole("tab")).toHaveCount(2);
  await tab(page, titles[2]!).click();
  await page.screenshot({ path: info.outputPath("related-mobile.png") });
  await more.click();
  await page.getByRole("menuitem", { name: "Close all side tabs" }).click();
  await expect(tabs).toHaveCount(0);
  await expect(page).toHaveURL(/\/work$/);
});

test("review another task while retaining a paused run's unsent note", async ({ app, page }) => {
  const ws = await app.workspace("Delivery planning");
  const c = (await app.call("conversations.create", { title: "Calls" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: c.id, text: "Draft list" }, ws);
  const finished = async () =>
    ((await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[]).find(
      (m) => m.run_id && m.state === "complete",
    )?.run_id;
  await expect.poll(finished).toBeTruthy();
  const run = await finished();
  await expect
    .poll(async () => ((await app.call("runs.get", { id: run }, ws)) as { ended_at?: number }).ended_at)
    .toBeTruthy();
  const task = (await app.call("tasks.create", { title: "Check notes" }, ws)) as Task;
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare("UPDATE runs SET state='over_budget' WHERE id=?").run(run!);
    db.prepare("UPDATE tasks SET run_id=? WHERE id=?").run(run!, task.id);
  } finally {
    db.close();
  }
  await page.setViewportSize({ width: 1440, height: 855 });
  await app.open(page, "/work?panel=task:" + task.id, ws);
  await keep(page).click();
  await detail(page).getByRole("button", { name: "View progress" }).click();
  const note = page.getByLabel("Anything it should know before it goes on");
  await note.fill("Do not send");
  await page.getByLabel("Turns", { exact: true }).fill("2");
  await tab(page, "Check notes").click();
  await expect(note).toHaveCount(0);
  await detail(page).getByRole("button", { name: "View progress" }).click();
  await expect(note).toHaveValue("Do not send");
  await expect(page.getByLabel("Turns", { exact: true })).toHaveValue("2");
  await groupOptions(page).click();
  await command(page, "Split down").click();
  await expect(group(page, 2)).toBeVisible();
  await expect(note).toHaveValue("Do not send");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("dialog", { name: "Details" })).toBeVisible();
  await expect(note).toHaveValue("Do not send");
  expect(await app.call("runs.get", { id: run }, ws)).toMatchObject({ state: "over_budget" });
});

test("a kept file restores its unsaved draft without copying it to a workspace file", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local review");
  const file = (await app.call("files.write", { path: "Prospects.txt", text: "Original" }, ws)) as {
    id: string;
  };
  await app.call("tasks.create", { title: "Check prospects" }, ws);
  await page.setViewportSize({ width: 1200, height: 800 });
  await app.open(page, "/work?panel=file:" + file.id, ws);
  const editor = page.getByRole("textbox", { name: "Contents of Prospects.txt" });
  await detail(page).getByRole("button", { name: "Edit", exact: true }).click();
  await editor.fill("Unpublished change");
  await keep(page).click();
  const size = page.getByRole("separator", { name: "Panel width" });
  await size.press("End");
  expect((await page.getByRole("main").boundingBox())!.width).toBeGreaterThanOrEqual(420);
  await page.getByRole("main").getByRole("button", { name: "Check prospects", exact: true }).click();
  await expect(editor).toHaveCount(0);
  await tab(page, "Prospects.txt").click();
  await expect(editor).toHaveValue("Unpublished change");
  await close(page).click();
  await expect(detail(page)).toHaveCount(0);
  expect(await app.call("files.read", { path: "Prospects.txt" }, ws)).toMatchObject({ text: "Original" });
});

test("kept titles do not travel to another workspace in the same window", async ({ app, page }) => {
  const first = await app.workspace("Private review");
  const next = await app.workspace("Team review");
  const file = (await app.call(
    "files.write",
    { path: "Private feedback.txt", text: "Private contents" },
    first,
  )) as { id: string };
  await app.call("tasks.create", { title: "Check private feedback" }, first);
  await app.call("tasks.create", { title: "Review team notes" }, next);
  await page.setViewportSize({ width: 1440, height: 860 });
  await app.open(page, "/work?panel=file:" + file.id, first);
  await keep(page).click();
  await expect(tab(page, "Private feedback.txt")).toBeVisible();
  await page.getByRole("main").getByRole("button", { name: "Check private feedback", exact: true }).click();
  await groupOptions(page).click();
  await command(page, "Split down").click();
  await expect(group(page, 2)).toBeVisible();
  await page.getByRole("button", { name: "Workspace: Private review" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Team review" }).click();
  await expect(page.getByText("Private contents")).toHaveCount(0);
  await expect(group(page, 2)).toHaveCount(0);
  await page.locator('a[href="/work"]').first().click();
  await page.getByRole("button", { name: "Review team notes", exact: true }).click();
  await keep(page).click();
  await expect(tab(page, "Review team notes")).toBeVisible();
  await expect(tab(page, "Private feedback.txt")).toHaveCount(0);
});

const group = (page: Page, n: number) => page.getByRole("tablist", { name: "Side tabs, group " + n });
const groupOptions = (page: Page, n?: number) =>
  page.getByRole("button", { name: n ? "Side tab options, group " + n : "Side tab options", exact: true });
const command = (page: Page, label: string) => page.getByRole("menuitem", { name: label, exact: true });
const groupMenu = (page: Page, n: number) =>
  page.getByRole("menu", { name: "Side tab options, group " + n, exact: true });

async function useGroupCommand(page: Page, n: number, label: string) {
  const menu = groupMenu(page, n);
  await groupOptions(page, n).click();
  await menu.getByRole("menuitem", { name: label, exact: true }).click();
  await expect(menu).toBeHidden();
}

test("drag to split and move tabs between stacked groups, with keyboard alternatives", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Dispatch desk");
  const titles = ["Check stock", "Pack orders", "Print a label", "Collect parcels"];
  for (const title of titles) await app.call("tasks.create", { title }, ws);
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/work", ws);
  const main = page.getByRole("main");
  for (const title of titles) {
    await main.getByRole("button", { name: title, exact: true }).click();
    await keep(page).click();
    await expect(tab(page, title)).toHaveAttribute("aria-selected", "true");
  }

  const panelWidth = (await detail(page).boundingBox())!.width;
  const mainWidth = (await main.boundingBox())!.width;
  const body = page.getByRole("tabpanel", { name: titles[3] });
  const box = (await body.boundingBox())!;
  await tab(page, titles[3]!).dragTo(body, { targetPosition: { x: box.width / 2, y: box.height - 12 } });
  await expect(group(page, 1).getByRole("tab")).toHaveCount(3);
  await expect(group(page, 2).getByRole("tab", { name: titles[3] })).toBeFocused();
  const top = page.getByRole("tabpanel", { name: titles[2] });
  const bottom = page.getByRole("tabpanel", { name: titles[3] });
  await expect(top.getByRole("heading", { name: titles[2] })).toBeVisible();
  expect((await bottom.boundingBox())!.y).toBeGreaterThan((await top.boundingBox())!.y);
  expect((await main.boundingBox())!.width).toBe(mainWidth);
  expect((await detail(page).boundingBox())!.width).toBe(panelWidth);

  await groupOptions(page, 1).press("Enter");
  const firstMenu = groupMenu(page, 1);
  await expect(firstMenu.getByRole("menuitem", { name: "Move tab left" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(firstMenu.getByRole("menuitem", { name: "Split down" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(firstMenu).toBeHidden();
  await expect(group(page, 2).getByRole("tab", { name: titles[2] })).toBeFocused();
  await expect(group(page, 3).getByRole("tab", { name: titles[3] })).toBeVisible();
  await groupOptions(page, 1).click();
  await expect(firstMenu.getByRole("menuitem", { name: "Split down" })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(firstMenu).toBeHidden();

  await useGroupCommand(page, 2, "Move tab to group above");
  await expect(group(page, 3)).toHaveCount(0);
  await expect(group(page, 1).getByRole("tab", { name: titles[2] })).toBeFocused();
  await tab(page, titles[0]!).dragTo(tab(page, titles[3]!));
  await expect(group(page, 2).getByRole("tab", { name: titles[0] })).toBeFocused();
  await expect(group(page, 2).getByRole("tab")).toHaveCount(2);

  await useGroupCommand(page, 2, "Move tab to group above");
  await expect(group(page, 1).getByRole("tab", { name: titles[0] })).toBeFocused();
  await useGroupCommand(page, 1, "Move tab to group below");
  await expect(group(page, 2).getByRole("tab", { name: titles[0] })).toBeFocused();

  // Close others from the menu of a tab that is not currently selected.
  await tab(page, titles[3]!).click({ button: "right" });
  await command(page, "Close other tabs").click();
  await expect(page.getByRole("tablist", { name: "Side tabs", exact: true }).getByRole("tab")).toHaveCount(1);
  await expect(tab(page, titles[3]!)).toBeFocused();
  await expect(page.getByRole("tabpanel", { name: titles[3] })).toBeVisible();
});

test("moving and maximizing a split keeps the live file editor and restores panel width", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Copy desk");
  const file = (await app.call("files.write", { path: "Draft.txt", text: "Published" }, ws)) as {
    id: string;
  };
  await app.call("tasks.create", { title: "Check copy" }, ws);
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/work?panel=file:" + file.id, ws);
  const resizer = page.getByRole("separator", { name: "Panel width" });
  const normalWidth = Number(await resizer.getAttribute("aria-valuenow")) + 16;
  await resizer.press("ArrowLeft");
  await expect(resizer).toHaveAttribute("aria-valuenow", String(normalWidth));
  const editor = page.getByRole("textbox", { name: "Contents of Draft.txt" });
  await detail(page).getByRole("button", { name: "Edit", exact: true }).click();
  await editor.fill("Private working text");
  await keep(page).click();
  await page.getByRole("main").getByRole("button", { name: "Check copy", exact: true }).click();
  await expect(tab(page, "Check copy")).toBeVisible();
  await keep(page).click();
  await tab(page, "Draft.txt").click();
  await expect(editor).toHaveValue("Private working text");
  const original = await editor.elementHandle();
  await groupOptions(page).click();
  await command(page, "Split down").click();
  await expect(group(page, 2).getByRole("tab", { name: "Draft.txt" })).toBeFocused();
  await expect(editor).toHaveValue("Private working text");
  await useGroupCommand(page, 2, "Maximize side panel");
  await expect(page.getByRole("main")).toBeHidden();
  await expect.poll(async () => (await detail(page).boundingBox())?.width ?? 0).toBeGreaterThan(normalWidth);
  await expect(resizer).toHaveCount(0);
  await expect(editor).toHaveValue("Private working text");
  const markDone = page
    .getByRole("tabpanel", { name: "Check copy" })
    .getByRole("button", { name: "Mark as done" });
  await markDone.click();
  const form = page.getByRole("dialog", { name: "Mark as done" });
  await form.getByLabel("Result").fill("Still needs review");
  await page.keyboard.press("Escape");
  await expect(form).toBeHidden();
  await expect(markDone).toBeFocused();
  await expect(editor).toHaveValue("Private working text");
  await useGroupCommand(page, 2, "Restore side panel");
  await expect(page.getByRole("main")).toBeVisible();
  await expect(resizer).toHaveAttribute("aria-valuenow", String(normalWidth));
  await expect.poll(async () => (await detail(page).boundingBox())?.width).toBe(normalWidth);
  await useGroupCommand(page, 2, "Move tab to group above");
  await expect(tab(page, "Draft.txt")).toBeFocused();
  expect(await original!.evaluate((node) => node.isConnected)).toBe(true);
  await expect(editor).toHaveValue("Private working text");
  expect(await app.call("files.read", { path: "Draft.txt" }, ws)).toMatchObject({ text: "Published" });
});

test("Hindi tab controls flatten into one narrow sheet and keep private layout out of browser storage", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Language desk");
  const titles = ["Private inventory", "Private checklist"];
  for (const title of titles) await app.call("tasks.create", { title }, ws);
  await page.addInitScript(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.setViewportSize({ width: 1440, height: 880 });
  await app.open(page, "/work", ws);
  for (const title of titles) {
    await page.getByRole("main").getByRole("button", { name: title, exact: true }).click();
    await page.getByRole("button", { name: "यह टैब रखें", exact: true }).click();
  }
  await page.getByRole("button", { name: "साइड टैब के विकल्प", exact: true }).click();
  await command(page, "टैब नीचे अलग करें").click();
  await expect(page.getByRole("tablist", { name: "साइड टैब, समूह 2" })).toBeVisible();

  await page.setViewportSize({ width: 390, height: 844 });
  const sheet = page.getByRole("dialog");
  await expect(sheet.getByRole("tablist", { name: "साइड टैब", exact: true }).getByRole("tab")).toHaveCount(2);
  await sheet.getByRole("tab", { name: titles[0] }).click();
  await expect(sheet.getByRole("tabpanel", { name: titles[0] })).toBeVisible();
  await expect(sheet.getByRole("tabpanel")).toHaveCount(1);
  await sheet.getByRole("button", { name: "साइड टैब के विकल्प", exact: true }).click();
  await expect(command(page, "टैब नीचे अलग करें")).toHaveCount(0);
  await expect(command(page, "साइड पैनल बड़ा करें")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(sheet).toBeVisible();

  await page.setViewportSize({ width: 1440, height: 880 });
  await expect(page.getByRole("tablist", { name: "साइड टैब, समूह 2" })).toBeVisible();
  const storage = await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }));
  for (const title of titles) expect(storage).not.toContain(title);
  const activeUrl = page.url();
  await page.reload();
  await expect(page).toHaveURL(activeUrl);
  await expect(tab(page, titles[0]!)).toBeVisible();
  await expect(tab(page, titles[1]!)).toHaveCount(0);
});

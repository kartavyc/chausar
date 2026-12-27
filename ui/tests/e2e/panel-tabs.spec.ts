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
  await app.call("tasks.create", { title: "Review team notes" }, next);
  await page.setViewportSize({ width: 1440, height: 860 });
  await app.open(page, "/chat/new?panel=file:" + file.id, first);
  await keep(page).click();
  await expect(tab(page, "Private feedback.txt")).toBeVisible();
  await page.getByRole("button", { name: "Who can read this chat?" }).click();
  await page
    .getByRole("region", { name: "Switch workspace" })
    .getByRole("button", { name: "Team review" })
    .click();
  await expect(page.getByText("Private contents")).toHaveCount(0);
  await page.locator('a[href="/work"]').first().click();
  await page.getByRole("button", { name: "Review team notes", exact: true }).click();
  await keep(page).click();
  await expect(tab(page, "Review team notes")).toBeVisible();
  await expect(tab(page, "Private feedback.txt")).toHaveCount(0);
});

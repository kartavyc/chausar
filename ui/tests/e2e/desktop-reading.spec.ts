import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";
import type { Task } from "../../src/contracts";

test("a compact desktop keeps the work beside a result and restores navigation on close", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Indigo Prints");
  const task = (await app.call("tasks.create", { title: "Check print margins" }, ws)) as Task;
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1100, height: 760 });
  await page.goto("http://tauri.localhost/work?panel=task:" + task.id);
  const side = page.getByRole("complementary", { name: "Details" });
  await expect(side.getByRole("heading", { name: task.title })).toBeVisible();
  const width = async () => (await page.getByRole("main").boundingBox())!.width;
  expect(await width()).toBeGreaterThanOrEqual(500);
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const navWidth = async () => (await nav.boundingBox())!.width;
  await expect.poll(navWidth).toBeLessThan(100);
  await side.getByRole("button", { name: "Close panel", exact: true }).click();
  await expect(side).toHaveCount(0);
  await expect.poll(navWidth).toBeGreaterThan(175);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto("http://tauri.localhost/work?panel=task:" + task.id);
  await expect(page.getByRole("dialog").getByRole("heading", { name: task.title })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toHaveCount(0);
});

test("activity can be read with the keyboard and short pages add no tab stop", async ({ page, app }) => {
  const ws = await app.workspace("Indigo Prints");
  for (let i = 0; i < 12; i++) await app.call("tasks.create", { title: "Print run " + i }, ws);
  await page.setViewportSize({ width: 1280, height: 540 });
  await app.open(page, "/activity", ws);
  const pane = page.locator("#page-scroll");
  await expect(pane).toHaveAttribute("tabindex", "0");
  await pane.focus();
  await page.keyboard.press("PageDown");
  await expect.poll(() => pane.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
  await page.setViewportSize({ width: 1280, height: 2400 });
  await expect(pane).not.toHaveAttribute("tabindex", "0");
});

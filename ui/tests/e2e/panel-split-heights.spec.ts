import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

const details = (page: Page) => page.getByRole("complementary", { name: "Details" });
const divider = (page: Page, first: number) =>
  details(page).getByRole("separator", { name: `Resize groups ${first} and ${first + 1}`, exact: true });
const bodies = (page: Page) => details(page).getByRole("tabpanel");

async function heights(page: Page) {
  return bodies(page).evaluateAll((panels) => panels.map((panel) => panel.getBoundingClientRect().height));
}

async function value(page: Page, first: number) {
  return Number(await divider(page, first).getAttribute("aria-valuenow"));
}

async function command(page: Page, action: string, group?: number) {
  const name = group === undefined ? "Side tab options" : `Side tab options, group ${group}`;
  await details(page).getByRole("button", { name, exact: true }).click();
  await page
    .getByRole("menu", { name, exact: true })
    .getByRole("menuitem", { name: action, exact: true })
    .click();
}

async function openTasks(page: Page, titles: string[]) {
  for (const name of titles) {
    await page.getByRole("main").getByRole("button", { name, exact: true }).click();
    await details(page).getByRole("button", { name: "Keep this tab", exact: true }).click();
    await expect(details(page).getByRole("tab", { name, exact: true })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  }
}

async function taskPanel(app: Stage, page: Page, titles: string[]) {
  const ws = await app.workspace(titles[0] + " desk");
  for (const title of titles) await app.call("tasks.create", { title }, ws);
  await page.setViewportSize({ width: 1440, height: 900 });
  await app.open(page, "/work", ws);
  await openTasks(page, titles);
  await command(page, "Split down");
  await expect(divider(page, 1)).toBeVisible();
}

test("drag or use the keyboard to resize groups and restore that size after reload", async ({
  app,
  page,
}) => {
  const titles = ["Pack samples", "Check labels"];
  await taskPanel(app, page, titles);
  const handle = divider(page, 1);
  await expect(handle).toHaveAttribute("aria-orientation", "horizontal");
  await expect(handle).toHaveAttribute("aria-controls", (await bodies(page).first().getAttribute("id"))!);
  const box = (await handle.boundingBox())!;
  const [top, bottom] = await heights(page);
  const start = await value(page, 1);
  const x = box.x + box.width / 2;
  const y = box.y + box.height / 2;
  await handle.focus();
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 48);
  await expect(handle).toHaveAttribute("aria-valuenow", String(start + 48));
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect(handle).toHaveAttribute("aria-valuenow", String(start));

  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x, y + 80, { steps: 5 });
  await expect(handle).toHaveAttribute("aria-valuenow", String(start + 80));
  await expect.poll(async () => Math.abs((await heights(page))[0]! - top! - 80)).toBeLessThan(2);
  await expect.poll(async () => Math.abs((await heights(page))[1]! - bottom! + 80)).toBeLessThan(2);
  await page.mouse.up();

  await handle.press("ArrowUp");
  const saved = start + 80 - 16;
  await expect(handle).toHaveAttribute("aria-valuenow", String(saved));
  await page.reload();
  // The address reopens the last task. Recreate the split to check that its size is device-local.
  await openTasks(page, titles);
  await command(page, "Split down");
  await expect(handle).toHaveAttribute("aria-valuenow", String(saved));

  await handle.press("Home");
  await expect(handle).toHaveAttribute("aria-valuenow", "160");
  await expect.poll(async () => (await heights(page))[0]!).toBeGreaterThanOrEqual(159);
  await handle.press("End");
  await expect(handle).toHaveAttribute("aria-valuenow", (await handle.getAttribute("aria-valuemax"))!);
  await expect.poll(async () => Math.abs((await heights(page))[1]! - 120)).toBeLessThan(2);
});

test("switching between two and three groups restores each layout after moving a tab", async ({
  app,
  page,
}) => {
  await taskPanel(app, page, ["Check stock", "Pack orders", "Arrange pickup"]);
  const first = divider(page, 1);
  const two = (await value(page, 1)) + 48;
  await first.press("Shift+ArrowDown");
  await expect(first).toHaveAttribute("aria-valuenow", String(two));

  await command(page, "Split down", 1);
  const second = divider(page, 2);
  await expect(second).toBeVisible();
  const initial = await heights(page);
  const upper = (await value(page, 1)) + 16;
  await first.press("ArrowDown");
  await expect(first).toHaveAttribute("aria-valuenow", String(upper));
  await expect.poll(async () => Math.abs((await heights(page))[2]! - initial[2]!)).toBeLessThan(2);
  const lower = (await value(page, 2)) + 48;
  await second.press("Shift+ArrowDown");
  await expect(first).toHaveAttribute("aria-valuenow", String(upper));
  await expect(second).toHaveAttribute("aria-valuenow", String(lower));

  await command(page, "Move tab to group above", 2);
  await expect(second).toHaveCount(0);
  await expect(first).toHaveAttribute("aria-valuenow", String(two));
  await command(page, "Split down", 1);
  await expect(first).toHaveAttribute("aria-valuenow", String(upper));
  await expect(second).toHaveAttribute("aria-valuenow", String(lower));

  await page.setViewportSize({ width: 1440, height: 420 });
  await expect(first).toHaveAttribute("aria-disabled", "true");
  await expect(second).toHaveAttribute("aria-disabled", "true");
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(first).toHaveAttribute("aria-valuenow", String(upper));
  await expect(second).toHaveAttribute("aria-valuenow", String(lower));
});

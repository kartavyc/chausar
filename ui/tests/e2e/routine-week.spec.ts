import { expect, test } from "./fixtures";
import type { RoutineRow } from "../../src/contracts";

test.use({ timezoneId: "Europe/Paris" });

test("inspect a busy week by keyboard, switch clocks and schedule only the reviewed day", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Weekly desk");
  for (const [i, title] of ["Lead review", "Brief", "Send notes", "Late payments"].entries()) {
    await app.call(
      "routines.save",
      {
        title,
        schedule: { cron: `30 ${8 + i * 2} * * *` },
        do: { op: "objects.query", input: { type: "customer" } },
      },
      ws,
    );
  }
  await app.open(page, "/routines", ws);
  await page.getByRole("radio", { name: "Week", exact: true }).click();
  const days = page.getByRole("group", { name: "Choose a day" });
  await expect(days.getByRole("button")).toHaveCount(7);
  await page.getByRole("button", { name: "Next week", exact: true }).click();
  const mon = days.getByRole("button", { name: /Monday.*4 events/ });
  await expect(mon).toBeVisible();
  await mon.press("ArrowRight");
  const tue = days.getByRole("button", { name: /Tuesday.*4 events/ });
  await expect(tue).toBeFocused();
  await expect(tue).toHaveAttribute("aria-pressed", "true");
  const agenda = page.getByRole("list", { name: /Tuesday/ });
  await expect(agenda.getByRole("listitem")).toHaveCount(4);
  await expect(agenda.getByText("Scheduled").filter({ visible: true })).toHaveCount(4);
  await expect(tue.getByText("+2 more")).toBeVisible();
  await page.screenshot({ path: info.outputPath("week.png") });
  await page.getByRole("button", { name: "Show my time" }).click();
  await expect(page.getByText("Device time · Europe/Paris")).toBeVisible();
  await expect(agenda.getByRole("listitem")).toHaveCount(4);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Add on this day" }).click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  const at = await editor.locator('input[type="datetime-local"]').inputValue();
  expect(new Date(at + "Z").getUTCDay()).toBe(2);
  expect(at).toMatch(/T09:00$/);
  await expect(editor.getByText("Scheduled in Europe/Paris")).toBeVisible();
  await editor.getByLabel("What to do").fill("Review interview notes.");
  const list = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  expect(await list()).toHaveLength(4);
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/panel=routine/);
  expect((await list()).find((r) => r.schedule.at === at)?.schedule.timezone).toBe("Europe/Paris");
});

test("browse empty weeks in either direction and return to today", async ({ app, page }) => {
  const ws = await app.workspace("Empty calendar");
  await app.open(page, "/routines?show=week", ws);
  const days = page.getByRole("group", { name: "Choose a day" });
  await expect(page.getByText("No individual events on this day.")).toBeVisible();
  await page.getByRole("button", { name: "Previous week" }).click();
  await expect(days.locator('[aria-current="date"]')).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add on this day" })).toHaveCount(0);
  await days.getByRole("button").first().press("ArrowLeft");
  await expect(days.getByRole("button").last()).toBeFocused();
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await expect(days.locator('[aria-current="date"]')).toHaveAttribute("aria-pressed", "true");
});

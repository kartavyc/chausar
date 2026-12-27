import type { RoutineRow } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";

for (const width of [1280, 390]) {
  test(
    "Manage routines across matching workspaces without changing this window " + width,
    async ({ fresh: app, page }, info) => {
      await app.call("providers.connect", { id: "openai", key: KEYS.good });
      const ws = await app.workspace("Studio " + width);
      const team = await app.workspace("Studio " + width);
      const plan = {
        title: "Plan the day",
        do: { prompt: "Check what needs attention" },
        schedule: { cron: "15 9 * * 1-5", timezone: "Asia/Kolkata" },
      };
      const list = async (w: string) => (await app.call("routines.list", {}, w)) as RoutineRow[];
      await app.call("routines.save", plan, ws);
      await app.call(
        "routines.save",
        { ...plan, do: { prompt: "Prepare the weekly review for the design team" }, title: "Studio review" },
        team,
      );
      await app.call(
        "routines.save",
        {
          ...plan,
          paused: true,
          title: "Draft Friday recap",
          schedule: { cron: "45 18 * * 5", timezone: "Europe/Paris" },
        },
        team,
      );
      await page.setViewportSize({ width, height: 860 });
      await app.open(page, "/settings/routines", ws);
      const one = page.getByRole("radio", { name: "This workspace", exact: true });
      const all = page.getByRole("radio", { name: "All workspaces", exact: true });
      const review = page.getByRole("button", { name: /Studio review/ });
      const own = page.getByRole("button", { name: /Plan the day/ });
      await expect(own).toBeVisible();
      await expect(review).toHaveCount(0);
      await all.click();
      await expect(review).toBeVisible();
      const suffix = team.slice(-4).toUpperCase();
      await expect(
        page.getByRole("region", { name: new RegExp(suffix + " · Studio") }).getByText("Studio review"),
      ).toBeVisible();
      await expect(page.getByText(/Europe\/Paris/).first()).toBeVisible();
      await page.screenshot({ path: info.outputPath("manage.png"), animations: "disabled" });
      await page.getByRole("combobox", { name: "Routine status" }).click();
      await page.getByRole("option", { name: "Paused" }).click();
      await expect(review).toHaveCount(0);
      await page.getByRole("combobox", { name: "Routine status" }).click();
      await page.getByRole("option", { name: "All statuses" }).click();
      const search = page.getByRole("searchbox", { name: "Find routines" });
      await search.fill("design team");
      await expect(own).toHaveCount(0);
      await expect(review).toBeVisible();
      await search.fill("Nothing to see here");
      await expect(page.getByText("No matching routines")).toBeVisible();
      await search.clear();
      await review.click();
      const dialog = page.getByRole("dialog");
      const action = (name: string) => dialog.getByRole("button", { name, exact: true }).click();
      await expect(dialog.getByText(new RegExp(suffix + " · Studio"))).toBeVisible();
      await action("Pause");
      await expect(dialog).toHaveCount(0);
      await expect(review).toContainText("Paused");
      await review.click();
      await action("Change");
      await dialog.getByRole("textbox", { name: /^Name/ }).fill("New studio review");
      await action("Save");
      await expect(dialog).toHaveCount(0);
      const renamed = page.getByRole("button", { name: /New studio review/ });
      await expect(renamed).toContainText("Paused");
      await renamed.click();
      await action("Resume");
      await expect(renamed).toContainText("On");
      await renamed.click();
      await action("Remove");
      await action("Remove");
      await expect(renamed).toHaveCount(0);
      expect((await list(team)).map((r) => r.title)).toEqual(["Draft Friday recap"]);
      expect((await list(ws)).map((r) => [r.title, r.state])).toEqual([["Plan the day", "active"]]);
      await one.click();
      await expect(own).toBeVisible();
      await expect(page.getByText("Draft Friday recap")).toHaveCount(0);
      await page.reload();
      await expect(own).toBeVisible();
      await expect(one).toBeChecked();
      await expect(page.getByText("Draft Friday recap")).toHaveCount(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    },
  );
}
test("A rename on another device survives an open editor", async ({ app, page }) => {
  const ws = await app.workspace("Two windows");
  const plan = { title: "Weekly review", do: { prompt: "Check open tasks" }, schedule: { every: "7d" } };
  const { id } = (await app.call("routines.save", plan, ws)) as RoutineRow;
  await app.open(page, "/settings/routines", ws);
  await page.getByRole("button", { name: /Weekly review/ }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Change", exact: true }).click();
  await dialog.getByRole("textbox", { name: /^Name/ }).fill("Earlier edit");
  await app.call("routines.save", { ...plan, title: "Latest title", id }, ws);
  await expect(page.getByText("Latest title").first()).toBeAttached();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog.getByRole("alert")).toContainText("changed since");
  await expect(dialog.getByRole("textbox", { name: /^Name/ })).toHaveValue("Earlier edit");
  expect(((await app.call("routines.get", { id }, ws)) as RoutineRow).title).toBe("Latest title");
});

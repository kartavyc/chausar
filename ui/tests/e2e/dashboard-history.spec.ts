import type { Dashboard, Snapshot } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const width of [1280, 390]) {
  test(
    "saved dashboard figures keep dates, groups, missing data and schedules distinct " + width,
    async ({ page, app }, info) => {
      const ws = await app.workspace("Daily review " + width);
      const d = (await app.call(
        "dashboards.save",
        {
          title: "Sales pulse",
          pages: [
            {
              title: "Outreach",
              widgets: [
                { title: "Leads", kind: "stat", query: { type: "lead" } },
                {
                  title: "Enquiries by source",
                  kind: "bar",
                  query: {
                    type: "lead",
                    group_by: [{ field: "source" }],
                    measures: [{ fn: "count", as: "enquiries" }],
                  },
                },
                { title: "Customers", kind: "stat", query: { type: "customer" } },
                { title: "Private note", kind: "text", options: { text: "Leave out of history." } },
              ],
            },
          ],
        },
        ws,
      )) as Dashboard;
      const save = async () => app.call("dashboards.snapshot", { id: d.id }, ws);
      const saved = async () =>
        (await app.call("dashboards.snapshots", { id: d.id, figures: [] }, ws)) as Snapshot[];
      const add = async (name: string, source: string) =>
        app.call("objects.create", { type: "lead", fields: { name, source } }, ws);
      await page.setViewportSize({ width, height: 905 });
      await save();
      await add("Private first", "referral");
      await save();
      await add("Private second", "website");
      await add("Private third", "referral");
      await app.open(page, "/dashboards/" + d.id, ws);
      const dialog = page.getByRole("dialog", { name: "Saved numbers" });
      await page.getByRole("button", { name: "Compare saved numbers" }).click();
      await expect(dialog.getByText("+1", { exact: true }).first()).toBeVisible();
      await dialog.getByRole("button", { name: "Save numbers now" }).click();
      await expect.poll(async () => (await saved()).length).toBe(3);
      await expect(dialog.getByText("+2", { exact: true }).first()).toBeVisible();
      await expect(dialog.getByText("—").first()).toBeVisible();
      await expect(dialog.getByText("Private", { exact: false })).toHaveCount(0);
      await expect(dialog.getByText("Customers", { exact: true })).toBeVisible();
      await dialog.getByRole("button", { name: "Changes only" }).click();
      await expect(dialog.getByText("Customers", { exact: true })).toHaveCount(0);
      await page.screenshot({ path: info.outputPath("history.png"), animations: "disabled" });
      expect(await dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
      await dialog.getByRole("combobox", { name: "Earlier save" }).click();
      await page.getByRole("option", { name: /Save 1$/ }).click();
      await expect(dialog.getByText("+3", { exact: true }).first()).toBeVisible();
      for (const [label, every] of [
        ["Every week", "weekly"],
        ["Every day", "daily"],
        ["Off", null],
      ] as const) {
        const choice = dialog.getByRole("radio", { name: label, exact: true });
        await choice.click();
        await expect
          .poll(async () => ((await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard).schedule)
          .toBe(every);
        await expect(choice).toBeChecked();
      }
      await page.keyboard.press("Escape");
      await expect(dialog).toHaveCount(0);
      expect(await saved()).toHaveLength(3);
    },
  );
}

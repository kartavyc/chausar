import { expect, test } from "./fixtures";
import type { Dashboard } from "../../src/contracts";

test("global search opens the matching dashboard page, excluding card content and other workspaces", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Orchard");
  const other = await app.workspace("Studio");
  const add = async (workspace: string, title: string) =>
    (await app.call(
      "dashboards.save",
      {
        title,
        pages: [
          { title: "Overview", widgets: [{ kind: "stat", title: "All leads", query: { type: "lead" } }] },
          {
            title: "Bookings",
            widgets: [
              {
                kind: "text",
                title: "Showroom visits",
                options: { text: "Follow up with Asha after the viewing" },
              },
            ],
          },
        ],
      },
      workspace,
    )) as Dashboard;
  await add(other, "Private showroom");
  const board = await add(ws, "Weekly viewings");
  await app.open(page, "/chat/new", ws);
  const dialog = page.getByRole("dialog", { name: "Search", exact: true });
  const search = dialog.getByRole("combobox");
  await expect(async () => {
    await page.keyboard.press("ControlOrMeta+k");
    await expect(search).toBeVisible({ timeout: 1000 });
  }).toPass();
  await search.fill("Weekly view");
  const hit = dialog.getByRole("option", { name: /Weekly viewings/ });
  await expect(hit).toBeVisible();
  await search.fill("Asha");
  await expect(hit).toHaveCount(0);
  await search.fill("Bookings");
  await expect(hit).toContainText("Bookings");
  await search.fill("showroom");
  await expect(hit).toContainText("Showroom visits");
  await expect(dialog).not.toContainText("Private showroom");
  await expect(dialog).not.toContainText("Follow up with Asha");
  await page.screenshot({ path: info.outputPath("find-page.png") });
  await hit.click();
  await expect(page).toHaveURL(app.url + "/dashboards/" + board.id + "?page=" + board.pages[1]!.id);
  await expect(page.getByText("Follow up with Asha after the viewing")).toBeVisible();
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

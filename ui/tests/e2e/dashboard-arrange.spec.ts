import type { Dashboard } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function report(app: Stage, ws: string) {
  return (await app.call(
    "dashboards.save",
    {
      title: "Partner report",
      pages: [
        {
          title: "Activity",
          widgets: [
            { kind: "stat", title: "Open leads", query: { type: "lead" } },
            { kind: "stat", title: "Customers", query: { type: "customer" } },
            { kind: "text", title: "Follow up", options: { text: "Get updated availability." } },
          ],
        },
        {
          title: "Delivery",
          widgets: [
            { kind: "text", title: "Next appointment", options: { text: "Confirm with the customer." } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
}

test("arrange cards on screen and by keyboard, undo, add a note and retain comments on the original card", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Partnerships");
  const d = await report(app, ws);
  const initial = d.pages[0]!.widgets![0]!;
  await app.call("dashboards.comment", { id: d.id, widget: initial.id, text: "Check all channels" }, ws);
  const read = async () => (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const editor = page.getByRole("dialog", { name: "Arrange dashboard" });
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const select = async (name: string, choice: string) => {
    await editor.getByRole("combobox", { name, exact: true }).click();
    await page.getByRole("option", { name: choice, exact: true }).click();
  };
  await button("Arrange").click();
  await editor.getByLabel("Dashboard name").fill("Discard me");
  await editor.getByRole("button", { name: "Cancel" }).click();
  expect((await read()).title).toBe("Partner report");
  await button("Arrange").click();
  await editor.getByLabel("Dashboard name").fill("Weekly review");
  await editor.getByLabel("Page name").fill("Bookings");
  await editor
    .getByRole("button", { name: "Open leads" })
    .dragTo(editor.getByRole("button", { name: "Customers" }));
  await expect(editor.getByText("Card 2 of 3")).toBeVisible();
  await button("Move card earlier").press("Enter");
  await expect(editor.getByText("Card 1 of 3")).toBeVisible();
  await button("Undo").click();
  await expect(editor.getByText("Card 2 of 3")).toBeVisible();
  await select("Width", "Half");
  await select("Height", "Tall");
  await page.screenshot({ path: info.outputPath("arrange.png") });
  await button("Add page").click();
  await editor.getByLabel("Page name").fill("Notes");
  await button("Move page earlier").press("Enter");
  await button("Add note").click();
  await editor.getByLabel("Card title").fill("What changed");
  await editor.getByLabel("Note text").fill("Bring forward the second meeting.");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(editor.getByLabel("Note text")).toHaveValue("Bring forward the second meeting.");
  await page.screenshot({ path: info.outputPath("arrange-narrow.png") });
  expect(await editor.evaluate((e) => e.scrollWidth)).toBeLessThanOrEqual(390);
  await select("Page to arrange", "Bookings");
  await editor.getByRole("button", { name: "Open leads" }).click();
  await select("Move to page", "Notes");
  expect((await read()).version).toBe(1);
  await button("Save changes").click();
  await expect(editor).toHaveCount(0);
  await page.reload();
  await expect(page.getByRole("heading", { name: "Weekly review" })).toBeVisible();
  await expect(page.getByText("Bring forward the second meeting.")).toBeVisible();
  const saved = await read();
  expect(saved.version).toBe(2);
  expect(saved.pages.map((p) => p.title)).toEqual(["Bookings", "Notes", "Delivery"]);
  expect(saved.pages[1]!.widgets![1]).toMatchObject({
    id: initial.id,
    query: initial.query,
    layout: { w: 6, h: 4 },
  });
  expect(await app.call("dashboards.comments", { id: d.id }, ws)).toEqual([
    expect.objectContaining({ widget_id: initial.id, text: "Check all channels" }),
  ]);
});

test("a concurrent edit offers a separate copy without replacing the newer dashboard", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Partner operations");
  const d = await report(app, ws);
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "Arrange", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Arrange dashboard" });
  await editor.getByLabel("Dashboard name").fill("My notes");
  await editor.getByRole("button", { name: "Follow up" }).click();
  await editor.getByLabel("Note text").fill("My changes");
  await app.call(
    "dashboards.save",
    { id: d.id, version: d.version, title: "Other edit", pages: d.pages },
    ws,
  );
  await expect(editor.getByText(/Another edit was saved/)).toBeVisible();
  await expect(editor.getByLabel("Note text")).toHaveValue("My changes");
  await editor.getByRole("button", { name: "Save as a copy" }).click();
  await expect(page.getByRole("heading", { name: "My notes" })).toBeVisible();
  await expect(page.getByText("My changes", { exact: true })).toBeVisible();
  const original = (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  expect(original.title).toBe("Other edit");
  expect(original.pages).toEqual(d.pages);
});

test("an empty page can be completed on a phone without asking an AI to edit it", async ({ app, page }) => {
  const ws = await app.workspace("Briefing");
  const d = (await app.call(
    "dashboards.save",
    { title: "Morning report", pages: [{ title: "Actions", widgets: [] }] },
    ws,
  )) as Dashboard;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/dashboards/" + d.id, ws);
  await expect(page.getByText("No cards on this page yet.")).toBeVisible();
  await page.getByRole("button", { name: "Arrange", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Arrange dashboard" });
  await edit.getByRole("button", { name: "Add page" }).click();
  await edit.getByRole("button", { name: "Remove empty page" }).click();
  await edit.getByRole("button", { name: "Add note" }).click();
  await edit.getByLabel("Note text").fill("Prepare the first proposal");
  await edit.getByRole("button", { name: "Save changes" }).click();
  await expect(edit).toHaveCount(0);
  await expect(page.getByRole("region", { name: "Next steps" })).toContainText("Prepare the first proposal");
  await expect(page.getByRole("button", { name: "Ask about this page" })).toHaveCount(0);
  const report = (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  expect(report.pages).toHaveLength(1);
  expect(report.pages[0]?.id).toBe(d.pages[0]?.id);
});

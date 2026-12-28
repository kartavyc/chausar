import type { Dashboard, Object as RecordRow } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage, workspaceName: string) {
  const ws = await app.workspace(workspaceName);
  await app.call(
    "objects.type_save",
    {
      name: "job",
      title: "Job",
      plural: "Jobs",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "stage", title: "Stage", kind: "select", options: ["Todo", "Doing", "Done"] },
        { key: "city", title: "City", kind: "text" },
        { key: "notes", title: "Staff notes", kind: "text" },
      ],
    },
    ws,
  );
  const first = (await app.call(
    "objects.create",
    {
      type: "job",
      fields: { name: "Paint the gate", stage: "Todo", city: "Pune", notes: "Bring primer" },
    },
    ws,
  )) as RecordRow;
  const second = (await app.call(
    "objects.create",
    {
      type: "job",
      fields: { name: "Fix the tap", stage: "Doing", city: "Jaipur", notes: "Washer size 12" },
    },
    ws,
  )) as RecordRow;
  const dashboard = (await app.call(
    "dashboards.save",
    {
      title: "Work board",
      pages: [
        {
          title: "Today",
          widgets: [
            {
              kind: "records",
              title: "Active jobs",
              layout: { x: 0, y: 0, w: 12, h: 5 },
              query: { records: { type: "job" } },
              options: { columns: ["stage", "city"], change: "stage" },
            },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  return { ws, first, second, dashboard };
}

test("keyboard board move reviews before writing, supports cancel and undo, and persists across reload", async ({
  app,
  page,
}) => {
  const { ws, first, second, dashboard } = await setup(app, "Workshop");
  await app.open(page, "/dashboards/" + dashboard.id, ws);

  const widget = page.getByRole("region", { name: "Active jobs" });
  const view = widget.getByRole("radiogroup", { name: "Show records as" });
  await view.getByRole("radio", { name: "Board", exact: true }).click();

  const todo = widget.getByRole("region", { name: "Todo", exact: true });
  const doing = widget.getByRole("region", { name: "Doing", exact: true });
  const done = widget.getByRole("region", { name: "Done", exact: true });
  await expect(todo).toContainText("Paint the gate");
  await expect(todo).toContainText("City: Pune");
  await expect(doing).toContainText("Fix the tap");
  await expect(widget).not.toContainText("Bring primer");

  // Keyboard move opens review without writing; cancelling keeps the record and restores focus.
  const moveGate = todo.getByRole("button", { name: "Move Paint the gate" });
  await moveGate.press("Enter");
  const gateMenu = page.getByRole("menu", { name: "Move Paint the gate" });
  await expect(gateMenu.getByRole("menuitem", { name: "Todo", exact: true })).toHaveCount(0);
  await gateMenu.getByRole("menuitem", { name: "Done", exact: true }).press("Enter");

  const gateReview = page.getByRole("dialog", { name: "Change Stage for Paint the gate" });
  await expect(gateReview).toBeVisible();
  await expect(gateReview).toContainText("Todo");
  await expect(gateReview.getByRole("combobox", { name: "New value" })).toContainText("Done");
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 1,
    fields: { stage: "Todo", notes: "Bring primer" },
  });

  await gateReview.getByRole("button", { name: "Cancel" }).click();
  await expect(gateReview).toHaveCount(0);
  await expect(moveGate).toBeFocused();
  await expect(todo).toContainText("Paint the gate");
  await expect(done).not.toContainText("Paint the gate");
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 1,
    fields: { stage: "Todo" },
  });

  // Commit the move through review.
  await moveGate.press("Enter");
  await gateMenu.getByRole("menuitem", { name: "Done", exact: true }).press("Enter");
  await expect(gateReview).toBeVisible();
  await gateReview.getByRole("button", { name: "Save change" }).click();
  await expect(gateReview).toHaveCount(0);

  await expect(done).toContainText("Paint the gate");
  await expect(todo).not.toContainText("Paint the gate");
  const status = widget.getByRole("status");
  await expect(status).toContainText("Stage saved for Paint the gate");
  await expect(status).toBeFocused();
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 2,
    fields: { stage: "Done", notes: "Bring primer" },
  });

  // Undo runs through the same review and puts the card back in its original column.
  await status.getByRole("button", { name: "Undo", exact: true }).click();
  await expect(gateReview).toBeVisible();
  await expect(gateReview).toContainText("Done");
  await expect(gateReview.getByRole("combobox", { name: "New value" })).toContainText("Todo");
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 2,
    fields: { stage: "Done" },
  });
  await gateReview.getByRole("button", { name: "Save change" }).click();
  await expect(gateReview).toHaveCount(0);

  await expect(todo).toContainText("Paint the gate");
  await expect(done).not.toContainText("Paint the gate");
  await expect(status).toContainText("Change undone");
  await expect(status.getByRole("button", { name: "Undo", exact: true })).toHaveCount(0);
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 3,
    fields: { stage: "Todo", notes: "Bring primer" },
  });

  // Commit a second card move so reload verifies both the undone and committed states.
  const moveTap = doing.getByRole("button", { name: "Move Fix the tap" });
  await moveTap.press("Enter");
  await page
    .getByRole("menu", { name: "Move Fix the tap" })
    .getByRole("menuitem", { name: "Done", exact: true })
    .press("Enter");
  const tapReview = page.getByRole("dialog", { name: "Change Stage for Fix the tap" });
  await tapReview.getByRole("button", { name: "Save change" }).click();
  await expect(tapReview).toHaveCount(0);
  await expect(done).toContainText("Fix the tap");

  await page.reload();
  await expect(widget).toContainText("Paint the gate");
  await expect(widget).toContainText("Fix the tap");
  await view.getByRole("radio", { name: "Board", exact: true }).click();
  await expect(todo).toContainText("Paint the gate");
  await expect(doing).not.toContainText("Fix the tap");
  await expect(done).toContainText("Fix the tap");
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 3,
    fields: { stage: "Todo", notes: "Bring primer" },
  });
  expect(await app.call("objects.get", { id: second.id }, ws)).toMatchObject({
    version: 2,
    fields: { stage: "Done", notes: "Washer size 12" },
  });
});

test("narrow phone Hindi board keeps labels localized without horizontal page overflow", async ({
  app,
  page,
}) => {
  const { ws, first, dashboard } = await setup(app, "कार्यशाला");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/dashboards/" + dashboard.id, ws);

  const widget = page.getByRole("region", { name: "Active jobs" });
  const view = widget.getByRole("radiogroup", { name: "रिकॉर्ड ऐसे दिखाएँ" });
  await view.getByRole("radio", { name: "बोर्ड", exact: true }).click();

  const todo = widget.getByRole("region", { name: "Todo", exact: true });
  const done = widget.getByRole("region", { name: "Done", exact: true });
  await expect(todo).toContainText("Paint the gate");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);

  const moveLabel = "Paint the gate को दूसरे कॉलम में ले जाएँ";
  await todo.getByRole("button", { name: moveLabel }).press("Enter");
  await page
    .getByRole("menu", { name: moveLabel })
    .getByRole("menuitem", { name: "Done", exact: true })
    .press("Enter");

  const review = page.getByRole("dialog", { name: "Paint the gate का Stage बदलें" });
  await expect(review).toBeVisible();
  await expect(review.getByRole("combobox", { name: "नया मान" })).toContainText("Done");
  expect(await review.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(390);

  await review.getByRole("button", { name: "बदलाव सहेजें", exact: true }).click();
  await expect(review).toHaveCount(0);
  await expect(done).toContainText("Paint the gate");

  const status = widget.getByRole("status");
  await expect(status).toContainText("Paint the gate का Stage सहेजा गया");
  await status.getByRole("button", { name: "वापस लें", exact: true }).click();
  await expect(review.getByRole("combobox", { name: "नया मान" })).toContainText("Todo");
  await review.getByRole("button", { name: "बदलाव सहेजें", exact: true }).click();
  await expect(review).toHaveCount(0);

  await expect(todo).toContainText("Paint the gate");
  await expect(status).toContainText("बदलाव वापस लिया गया");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  expect(await app.call("objects.get", { id: first.id }, ws)).toMatchObject({
    version: 3,
    fields: { stage: "Todo" },
  });
});

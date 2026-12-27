import type { Page } from "@playwright/test";
import type { Dashboard, Object as RecordRow, QueryResult } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Fictional lab");
  const name = { key: "name", title: "Name", kind: "text", required: true };
  await app.call(
    "objects.type_save",
    {
      name: "batch",
      title: "Batch",
      plural: "Batches",
      title_field: "name",
      fields: [name, { key: "phase", title: "Phase", kind: "text" }],
    },
    ws,
  );
  await app.call(
    "objects.type_save",
    {
      name: "sample",
      title: "Sample",
      plural: "Samples",
      title_field: "name",
      fields: [
        name,
        { key: "batch", title: "Batch", kind: "relation", to: ["batch"] },
        { key: "reference_sample", title: "Reference sample", kind: "relation", to: ["sample"] },
        { key: "medium", title: "Medium", kind: "text" },
        { key: "weight", title: "Weight", kind: "integer" },
      ],
    },
    ws,
  );
  const create = (type: string, fields: object) =>
    app.call("objects.create", { type, fields }, ws) as Promise<RecordRow>;
  const earlier = await create("batch", { name: "Released batch", phase: "released" });
  const current = await create("batch", { name: "Held batch", phase: "held" });
  const sample = await create("sample", {
    name: "Rain sample",
    batch: earlier.id,
    medium: "Water",
    weight: 12,
  });
  const crossed = (await app.call(
    "objects.update",
    {
      id: sample.id,
      version: sample.version,
      fields: { batch: current.id },
      source: "import:fixture",
    },
    ws,
  )) as RecordRow;
  const stable = await create("sample", { name: "Air sample", batch: current.id, medium: "Air", weight: 8 });
  const query = {
    type: "sample",
    where: [{ field: "batch.phase", op: "eq", value: "held" }],
    measures: [{ fn: "sum", field: "weight", as: "weight" }],
  };
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Sample weights",
      pages: [
        {
          title: "Today",
          widgets: [
            { id: "total", kind: "stat", title: "Held weight", query },
            {
              id: "chart",
              kind: "bar",
              title: "Held weight by medium",
              query: { ...query, group_by: [{ field: "medium" }] },
            },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  return { ws, earlier, current, crossed, stable, board, path: "/dashboards/" + board.id };
}

async function reviewTotal(page: Page, hindi = false) {
  const card = page.getByRole("region", { name: "Held weight", exact: true });
  await card.getByRole("button", { name: hindi ? "मूल रिकॉर्ड देखें" : "See source records" }).click();
  const sheet = page.getByRole("dialog", { name: "Held weight", exact: true });
  await sheet
    .getByRole("button", { name: hindi ? "Rain sample के लिंक देखें" : "Review links for Rain sample" })
    .click();
  return sheet;
}

test("an owner traces a chart value, previews a single link correction and sees both figures refresh", async ({
  app,
  page,
}) => {
  const { ws, earlier, current, crossed, stable, board, path } = await setup(app);
  await app.open(page, path, ws);
  const total = page.getByRole("region", { name: "Held weight", exact: true });
  await expect(total).toContainText("20");
  const chart = page.getByRole("region", { name: "Held weight by medium" });
  await chart.getByRole("button", { name: "See the numbers and records" }).click();
  const sheet = page.getByRole("dialog", { name: "Held weight by medium" });
  await sheet.getByRole("button", { name: "Water", exact: true }).click();
  await expect(sheet.getByText("Current figure: 12")).toBeVisible();
  await sheet.getByRole("button", { name: "Review links for Rain sample" }).click();
  await expect(sheet.getByText("Earlier links")).toBeVisible();
  await expect(sheet.getByText("Released batch")).toBeVisible();
  await expect(sheet.getByText("Current links", { exact: true })).toBeVisible();
  await expect(sheet.getByText("Held batch")).toBeVisible();
  const review = sheet.getByRole("button", { name: "Review change to Batch" });
  await review.click();
  const preview = page.getByRole("dialog", { name: "Review link correction" });
  await expect(preview).toContainText("Change Batch on Rain sample.");
  await expect(preview).toContainText("Held batch");
  await expect(preview).toContainText("Released batch");
  await preview.getByRole("button", { name: "Cancel" }).click();
  expect(await app.call("objects.get", { id: crossed.id }, ws)).toMatchObject({
    version: crossed.version,
    fields: { batch: current.id },
  });
  await review.click();
  await preview.getByRole("button", { name: "Save correction" }).click();
  await expect(preview).toBeHidden();
  await expect(sheet.getByText("Matching records: 0")).toBeVisible();
  await expect(sheet.getByText("Rain sample")).toHaveCount(0);
  await sheet.getByRole("button", { name: "Back to all" }).click();
  await expect(sheet.getByRole("button", { name: "Water", exact: true })).toHaveCount(0);
  await expect(sheet.getByRole("button", { name: "Air", exact: true })).toBeVisible();
  await sheet.getByRole("button", { name: "Close" }).click();
  await expect(total).toContainText("8");
  await total.getByRole("button", { name: "See source records" }).click();
  const updated = page.getByRole("dialog", { name: "Held weight", exact: true });
  await expect(updated.getByText("Current figure: 8")).toBeVisible();
  await expect(updated.getByText("Air sample")).toBeVisible();
  await expect(updated.getByText("Rain sample")).toHaveCount(0);
  expect(await app.call("objects.get", { id: crossed.id }, ws)).toMatchObject({
    version: crossed.version + 1,
    fields: { batch: earlier.id, weight: 12 },
    archived: false,
  });
  expect(await app.call("objects.get", { id: stable.id }, ws)).toMatchObject({
    version: stable.version,
    fields: stable.fields,
  });
  const data = (await app.call("dashboards.data", { id: board.id }, ws)) as Record<string, QueryResult>;
  expect(data.total?.groups?.[0]?.measures.weight).toBe(8);
});

test("the correction detects a save race after the preview in narrow Hindi", async ({ app, page }) => {
  const { ws, current, crossed, path } = await setup(app);
  await page.setViewportSize({ width: 390, height: 760 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  let raced = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage(async (message) => {
      if (typeof message === "string" && JSON.parse(message).op === "objects.update" && !raced) {
        raced = true;
        await app.call(
          "objects.update",
          { id: crossed.id, version: crossed.version, fields: { weight: 15 } },
          ws,
        );
      }
      engine.send(message);
    });
  });
  await app.open(page, path, ws);
  const sheet = await reviewTotal(page, true);
  await sheet.getByRole("button", { name: "Batch में बदलाव देखें" }).click();
  const preview = page.getByRole("dialog", { name: "लिंक का सुधार देखें" });
  await expect(preview.getByText("सहेजने के बाद का लिंक")).toBeVisible();
  expect(await preview.evaluate((el) => el.scrollWidth)).toBeLessThanOrEqual(
    await preview.evaluate((el) => el.clientWidth),
  );
  const save = preview.getByRole("button", { name: "सुधार सहेजें" });
  await save.click();
  await expect(preview.getByRole("alert")).toHaveText(
    "रिकॉर्ड या लिंक के सबूत बदल गए हैं। सहेजने से पहले अभी के लिंक देखें।",
  );
  expect(raced).toBe(true);
  await expect(save).toBeDisabled();
  expect(await app.call("objects.get", { id: crossed.id }, ws)).toMatchObject({
    version: crossed.version + 1,
    fields: { batch: current.id, weight: 15 },
  });
});

test("a paired viewer can inspect the same evidence and cannot save a correction", async ({ app, page }) => {
  const { ws, earlier, current, crossed, path } = await setup(app);
  const read = await viewer(app, page, [ws], "Fixture viewing device");
  await page.goto(app.url + path);
  const sheet = await reviewTotal(page);
  await expect(sheet.getByText("Released batch")).toBeVisible();
  await expect(sheet.getByText("Held batch")).toBeVisible();
  await expect(sheet.getByText("Only the workspace owner can correct links here.")).toBeVisible();
  await expect(sheet.getByRole("button", { name: "Review change to Batch" })).toHaveCount(0);
  await expect(
    read(
      "objects.update",
      {
        id: crossed.id,
        version: crossed.version,
        fields: { batch: earlier.id },
      },
      ws,
    ),
  ).rejects.toThrow();
  await sheet.getByRole("button", { name: "Back to source records" }).click();
  await expect(sheet.getByText("Current figure: 20")).toBeVisible();
  expect(await app.call("objects.get", { id: crossed.id }, ws)).toMatchObject({
    version: crossed.version,
    fields: { batch: current.id },
  });
});

test("indirect conflicting links are visible without guessing which record to edit", async ({
  app,
  page,
}) => {
  const { ws, crossed, stable } = await setup(app);
  await app.call(
    "objects.update",
    {
      id: crossed.id,
      version: crossed.version,
      fields: { batch: null, reference_sample: stable.id },
    },
    ws,
  );
  const board = (await app.call(
    "dashboards.save",
    {
      title: "All sample weights",
      pages: [
        { title: "Today", widgets: [{ kind: "stat", title: "Held weight", query: { type: "sample" } }] },
      ],
    },
    ws,
  )) as Dashboard;
  await app.open(page, "/dashboards/" + board.id, ws);
  const sheet = await reviewTotal(page);
  await expect(sheet.getByText("Released batch")).toBeVisible();
  await expect(sheet.getByText("Held batch")).toBeVisible();
  await expect(sheet.getByText("Reference sample")).toBeVisible();
  await expect(sheet.getByText("These links need to be checked in their source records.")).toBeVisible();
  await expect(sheet.getByRole("button", { name: /Review change/ })).toHaveCount(0);
});

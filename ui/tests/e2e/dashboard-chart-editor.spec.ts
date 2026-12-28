import type { Dashboard } from "../../src/contracts";
import { test, expect, type Stage } from "./fixtures";

async function empty(app: Stage, workspace: string) {
  return (await app.call(
    "dashboards.save",
    { title: "Test measurements", pages: [{ title: "Trials", widgets: [] }] },
    workspace,
  )) as Dashboard;
}

test("create a chart in Arrange and edit the same card after reloading", async ({ app, page }) => {
  const ws = await app.workspace("Chart trials");
  const d = await empty(app, ws);
  const read = async () => (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  await app.open(page, `/dashboards/${d.id}`, ws);
  await page.getByRole("button", { name: "Arrange", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Arrange dashboard" });
  const preview = editor.getByRole("region", { name: "Chart preview", exact: true });
  const save = editor.getByRole("button", { name: "Save changes" });
  const csv = editor.getByLabel("Chart data (CSV)");
  const kind = editor.getByRole("combobox", { name: "Chart type" });
  await editor.getByRole("button", { name: "Add chart" }).click();
  await editor.getByLabel("Card title").fill("Batch readings");
  await kind.click();
  await page.getByRole("option", { name: "Scatter plot" }).click();
  await csv.fill("X,Y,Sample\n2,NaN,First");
  await expect(save).toBeDisabled();
  await expect(preview).toHaveCount(0);
  await expect(editor.getByText("Check the columns, rows and values for this chart type.")).toBeVisible();
  await expect(
    app.call(
      "dashboards.save",
      {
        id: d.id,
        version: d.version,
        title: d.title,
        pages: [
          {
            ...d.pages[0],
            widgets: [
              { kind: "chart", title: "Bad chart", options: { chart: "scatter", csv: "X,Y\n3,NaN" } },
            ],
          },
        ],
      },
      ws,
    ),
  ).rejects.toThrow("Some widgets do not work yet");
  expect((await read()).version).toBe(d.version);
  const data = 'X,Y,Sample\n3.20,10,"First, trial"';
  await csv.fill(data);
  await editor.getByLabel("Unit (optional)").fill("mm");
  await preview.getByRole("button", { name: "View data" }).click();
  await expect(preview.getByRole("cell", { name: "3.20", exact: true })).toBeVisible();
  await expect(preview.getByRole("cell", { name: "First, trial", exact: true })).toBeVisible();
  await save.click();
  await expect(editor).toHaveCount(0);
  const first = (await read()).pages[0]!.widgets![0]!;
  expect(first).toMatchObject({
    kind: "chart",
    query: null,
    options: { chart: "scatter", csv: data, unit: "mm" },
  });

  await page.reload();
  const card = page.getByRole("region", { name: "Batch readings", exact: true });
  await card.getByRole("button", { name: "View data" }).click();
  await expect(card.getByRole("cell", { name: "3.20", exact: true })).toBeVisible();
  await card.getByRole("button", { name: "About Batch readings" }).click();
  await expect(page.getByRole("menuitem", { name: "Watch this number" })).toHaveCount(0);
  await page.getByRole("menuitem", { name: "Change it" }).click();
  await expect(csv).toHaveValue(data);
  await kind.click();
  await page.getByRole("option", { name: "Gauge" }).click();
  await expect(save).toBeDisabled();
  await csv.fill("Actual,Target\n27,25");
  await expect(preview.getByText("108.0%")).toBeVisible();
  await save.click();
  await expect(card.getByText("108.0%")).toBeVisible();
  const updated = await read();
  expect(updated.version).toBe(d.version + 2);
  expect(updated.pages[0]!.widgets).toEqual([
    expect.objectContaining({
      id: first.id,
      layout: first.layout,
      options: { chart: "gauge", csv: "Actual,Target\n27,25", unit: "mm", horizontal: false, stacked: false },
    }),
  ]);
});

test("a chart draft in Hindi retains its cells when the dashboard version changes", async ({ app, page }) => {
  const ws = await app.workspace("Timeline trials");
  const d = await empty(app, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, `/dashboards/${d.id}`, ws);
  await page.getByRole("button", { name: "सजाएँ", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "डैशबोर्ड सजाएँ" });
  await editor.getByRole("button", { name: "चार्ट जोड़ें" }).click();
  await editor.getByRole("combobox", { name: "चार्ट का प्रकार" }).click();
  await page.getByRole("option", { name: "गैंट चार्ट" }).click();
  const csv = editor.getByLabel("चार्ट के आँकड़े (CSV)");
  const data = "काम,शुरुआत,अंत\nजाँच,2026-12-28,2026-12-26";
  await csv.fill(data);
  const preview = editor.getByRole("region", { name: "चार्ट की झलक" });
  await preview.getByRole("button", { name: "आँकड़े देखें" }).click();
  await expect(preview.getByRole("cell", { name: "जाँच" })).toBeVisible();

  await app.call(
    "dashboards.save",
    { id: d.id, title: "Another version", version: d.version, pages: d.pages },
    ws,
  );
  await expect(editor.getByRole("button", { name: "कॉपी सहेजें" })).toBeVisible();
  await expect(csv).toHaveValue(data);
  await editor.getByRole("button", { name: "कॉपी सहेजें" }).click();
  const card = page.getByRole("region", { name: "चार्ट", exact: true });
  await card.getByRole("button", { name: "आँकड़े देखें" }).click();
  await expect(card.getByRole("cell", { name: "जाँच" })).toBeVisible();
  const original = (await app.call("dashboards.get", { id: d.id }, ws)) as Dashboard;
  expect(original).toMatchObject({ title: "Another version", version: d.version + 1, pages: d.pages });
});

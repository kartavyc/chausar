import type { Page } from "@playwright/test";
import type { Dashboard } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, test } from "./fixtures";

async function interceptPrint(page: Page, failFirst = false) {
  await page.addInitScript((fail) => {
    window.print = () => {
      const calls = Number(document.body.dataset.printCalls ?? 0) + 1;
      document.body.dataset.printCalls = String(calls);
      if (fail && calls === 1) throw new Error("Print unavailable in this test window");
      window.dispatchEvent(new Event("beforeprint"));
    };
  }, failFirst);
}

async function sheets(page: Page) {
  const pdf = (await page.pdf({ format: "A4", preferCSSPageSize: true })).toString("latin1");
  expect(pdf.startsWith("%PDF-")).toBe(true);
  return [...pdf.matchAll(/\/Type\s*\/Page\b/g)].length;
}

test("a viewer prints just the selected page and a long chart across sheets", async ({ app, page }) => {
  test.slow();
  await interceptPrint(page, true);
  const ws = await app.workspace("Paper figures");
  await app.call(
    "objects.type_save",
    {
      name: "print_sample",
      title: "Sample",
      plural: "Samples",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "batch", title: "Batch", kind: "text" },
      ],
    },
    ws,
  );
  const batch = (i: number) => `Fabric swatch batch ${String(i + 1).padStart(2, "0")}`;
  for (let i = 0; i < 64; i++) {
    await app.call(
      "objects.create",
      { type: "print_sample", fields: { name: `Private swatch ${i + 1}`, batch: batch(i) } },
      ws,
    );
  }
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Swatch dashboard",
      pages: [
        {
          title: "Overview",
          widgets: [{ kind: "text", title: "Overview note", options: { text: "Opening page only" } }],
        },
        {
          title: "Batch counts",
          widgets: [
            {
              kind: "bar",
              title: "Count by batch",
              query: { type: "print_sample", group_by: [{ field: "batch" }], limit: 80 },
            },
            {
              kind: "records",
              title: "Workspace sample rows",
              query: { records: { type: "print_sample", limit: 1 } },
              options: { columns: ["batch"] },
            },
            {
              kind: "line",
              title: "Batch trend",
              query: { type: "print_sample", group_by: [{ field: "batch" }], limit: 8 },
            },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  await viewer(app, page, [ws], "Print viewer");
  await page.goto(`${app.url}/dashboards/${board.id}?page=${board.pages[1]!.id}`);
  const live = page.getByRole("region", { name: "Workspace sample rows" });
  await expect(live.getByText(/Private swatch/)).toBeVisible();
  const action = page.getByRole("button", { name: "Print / Save PDF" });
  const paper = page.locator("[data-dashboard-print]");
  await action.click();
  await expect(
    page.getByText("Printing is unavailable here. Open Chausar in a browser and try again.").first(),
  ).toBeVisible();
  await expect(paper).toHaveCount(0);
  await action.click();
  await expect(page.locator("body")).toHaveAttribute("data-print-calls", "2");
  await expect(paper).toBeHidden();

  await page.emulateMedia({ media: "print", colorScheme: "dark" });
  await expect(paper.getByRole("heading", { name: "Batch counts" })).toBeVisible();
  await expect(paper.getByText("Live tables stay in the workspace.")).toBeVisible();
  await expect(live).toBeHidden();
  await expect(action).toBeHidden();
  await expect(paper).not.toContainText(/Opening page only|Private swatch|Workspace sample rows/);
  const chart = paper.getByRole("figure", { name: "Count by batch" });
  await expect(chart.locator("ul > li")).toHaveCount(64);
  await expect(chart.locator("ul").getByText(batch(63))).toBeVisible();
  await expect(chart.locator("ul")).toHaveCSS("display", "block");
  await expect(paper.getByRole("figure", { name: "Batch trend" }).locator("svg")).toBeVisible();
  await expect(paper).toHaveCSS("color", "rgb(22, 24, 27)");
  expect(await sheets(page)).toBeGreaterThanOrEqual(2);

  await page.evaluate(() => window.dispatchEvent(new Event("afterprint")));
  await page.emulateMedia({ media: null });
  await expect(paper).toHaveCount(0);
  await expect(live.getByText(/Private swatch/)).toBeVisible();
  await expect(action).toBeEnabled();
});

test("a long report prints the full table with repeatable column headers", async ({ app, page }) => {
  await interceptPrint(page);
  const ws = await app.workspace("Paper reports");
  const board = (await app.call(
    "dashboards.save",
    { title: "Stock reports", pages: [{ title: "Overview", widgets: [] }] },
    ws,
  )) as Dashboard;
  const rows = Array.from({ length: 120 }, (_, i) => `| Stock line ${i + 1} | ${i + 9} |`);
  const body = ["| Item | Count |", "| --- | ---: |", ...rows, "", "End of stock count."].join("\n");
  const saved = (await app.call(
    "dashboards.report_save",
    { id: board.id, version: board.version, title: "Stock count", format: "markdown", body },
    ws,
  )) as Dashboard;
  await app.open(page, `/dashboards/${saved.id}?page=${saved.pages[1]!.id}`, ws);
  const iframe = page.getByRole("region", { name: "Report page" }).locator("iframe");
  await expect(iframe).toHaveAttribute("sandbox", "");
  await expect(iframe.contentFrame().getByText("Stock line 1", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Print / Save PDF" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-print-calls", "1");
  await page.emulateMedia({ media: "print" });
  const paper = page.locator("[data-dashboard-print]");
  const table = paper.getByRole("table");
  await expect(iframe).toBeHidden();
  await expect(table.locator("thead")).toHaveCSS("display", "table-header-group");
  await expect(table.locator("tbody > tr")).toHaveCount(120);
  await expect(table.getByText("Stock line 120", { exact: true })).toBeVisible();
  await expect(paper.getByText("End of stock count.")).toBeVisible();
  expect(await sheets(page)).toBeGreaterThanOrEqual(3);
});

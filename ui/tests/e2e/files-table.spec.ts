import { readFileSync } from "node:fs";
import { expect, test } from "./fixtures";

test("switch sheets, search, sort and review saved formula values without changing a workbook", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Workshop inventory");
  // Generated from only the invented examples in crates/files/tests/table.rs.
  const base64 = readFileSync(
    new URL("../../../crates/files/tests/tables/seller-workbook.xlsx", import.meta.url),
  ).toString("base64");
  const file = (await app.call("files.write", { path: "seller.xlsx", base64 }, ws)) as { id: string };
  await app.open(page, "/files?file=" + file.id, ws);
  const sheet = page.getByRole("combobox", { name: "Sheet", exact: true });
  await expect(sheet).toHaveText("Summary");
  await expect(page.getByRole("cell", { name: "Orders" })).toBeVisible();
  const choose = async (name: string) => {
    await sheet.click();
    await page.getByRole("option", { name }).click();
  };
  await choose("Transactions");
  await page.getByRole("button", { name: "Expand preview" }).click();
  await expect(page.getByRole("button", { name: "seller.xlsx", exact: true })).toBeHidden();
  const table = page.getByRole("table");
  const filter = page.getByRole("searchbox", { name: "Search rows" });
  await expect(table.getByText("Commission")).toHaveCount(3);
  await expect(table.getByText(/HYPERLINK/)).toHaveCount(1);
  await expect(table.getByRole("link")).toHaveCount(0);
  await expect(table.getByTitle("Saved formula result")).toHaveCount(1);
  await filter.fill("COMMISSION");
  await expect(table.getByText("Principal")).toHaveCount(0);
  await table.getByRole("button", { name: "Amount" }).click();
  await expect(table.getByRole("row").nth(1)).toContainText("-374.85");
  await page.screenshot({ path: info.outputPath("workbook.png") });
  await table.getByRole("button", { name: "Amount" }).click();
  await expect(table.getByRole("row").nth(1)).toContainText("-134.85");
  await page.getByText("Below the table").click();
  await expect(page.getByText(/3951\.8/)).toBeVisible();
  await page.getByRole("button", { name: "Show file list" }).click();
  await expect(filter).toHaveValue("COMMISSION");
  await choose("Notes");
  await expect(page.getByText("No rows below the header.")).toBeVisible();
  await expect(filter).toHaveValue("");
  await expect(table.getByText("Amounts in rupees")).toBeVisible();
  await choose("Summary");
  await expect(table.getByText("Orders")).toBeVisible();
  expect(await app.call("files.read", { id: file.id, encoding: "base64" }, ws)).toMatchObject({ base64 });
});

test("CSV search covers rows beyond the small preview and never mounts every row", async ({ app, page }) => {
  const ws = await app.workspace("Table search");
  const text = "Name,Number\n" + Array.from({ length: 650 }, (_, i) => "Sample " + i + "," + i).join("\n");
  const { id } = (await app.call("files.write", { path: "leads.csv", text }, ws)) as { id: string };
  await app.open(page, "/files?file=" + id, ws);
  const table = page.getByRole("table");
  await expect(table.getByRole("row")).toHaveCount(26);
  await page.getByRole("button", { name: "Next rows" }).click();
  await expect(table.getByText("Sample 25", { exact: true })).toBeVisible();
  const filter = page.getByRole("searchbox", { name: "Search rows" });
  await filter.fill("sample 649");
  await expect(table.getByText("Sample 649", { exact: true })).toBeVisible();
  await filter.fill("unavailable");
  await expect(page.getByText("No matching rows.")).toBeVisible();
  await filter.fill("");
  await expect(table.getByText("Sample 0", { exact: true })).toBeVisible();
});

test("empty CSV and invalid workbook have useful, read-only recovery", async ({ app, page }) => {
  const ws = await app.workspace("Unreadable workbook");
  const empty = (await app.call("files.write", { path: "empty.csv", text: "" }, ws)) as { id: string };
  const bad = (await app.call("files.write", { path: "bad.xlsx", text: "not a workbook" }, ws)) as {
    id: string;
  };
  await app.open(page, "/files?file=" + empty.id, ws);
  await expect(page.getByText("This file is empty.")).toBeVisible();
  await page.goto(app.url + "/files?file=" + bad.id);
  await expect(page.getByText("This sheet is empty or could not be read.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Edit", exact: true })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Download", exact: true }).first()).toBeVisible();
});

test("a large table is explicitly labeled as a sample and stays bounded", async ({ app, page }) => {
  const ws = await app.workspace("Large table");
  const cols = Array.from({ length: 80 }, (_, i) => "Field " + i).join(",");
  const row = Array.from({ length: 80 }, (_, i) => String(i)).join(",");
  const text = cols + "\n" + (row + "\n").repeat(1000);
  const { id } = (await app.call("files.write", { path: "wide.csv", text }, ws)) as { id: string };
  await app.open(page, "/files?file=" + id, ws);
  await expect(page.getByText(/Only a sample could be loaded/)).toBeVisible();
  await expect(page.getByRole("table").getByRole("row")).toHaveCount(6);
  await expect(page.getByText(/1,?000 rows in total/)).toBeVisible();
});

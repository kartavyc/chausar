import { readFileSync } from "node:fs";
import type { Dashboard } from "../../src/contracts";
import { expect, test } from "./fixtures";

const shop = readFileSync(
  new URL("../../../crates/dashboards/tests/shop-week.html", import.meta.url),
  "utf8",
);

test("a shop owner corrects the weekly report, reads it on a phone and reopens both tabs", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Neem Lane Grocers");
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Shop diary",
      pages: [{ title: "Overview", widgets: [] }],
    },
    ws,
  )) as Dashboard;
  const attempts: string[] = [];
  await page.route("**/api/report-trap", async (route) => {
    attempts.push(route.request().url());
    await route.abort();
  });
  await app.open(page, "/dashboards/" + board.id, ws);
  await page.getByRole("button", { name: "Add report" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("radio", { name: "HTML" }).click();
  await dialog.getByLabel("Report title").fill("Stock for Monday");
  const source = dialog.getByLabel("Report source");
  const preview = dialog.getByRole("button", { name: "Preview report" });
  const broken = shop.replace("font-size: 32px", "background: url(/api/report-trap)");
  await source.fill(broken);
  await preview.click();
  await expect(dialog.getByText(/Check style rule 5/)).toBeVisible();
  await expect(dialog.locator("iframe")).toHaveCount(0);
  await expect(source).toHaveValue(broken);
  await source.fill(shop);
  await preview.click();
  const chart = "Tea sales rose from 9 to 15 packs";
  await expect(dialog.frameLocator("iframe").getByRole("img", { name: chart })).toBeVisible();
  await dialog.getByRole("button", { name: "Save report" }).click();

  const viewer = page.getByRole("region", { name: "Report page" });
  const frame = viewer.locator("iframe");
  const doc = frame.contentFrame();
  await expect(frame).toHaveAttribute("sandbox", "");
  await expect(frame).toHaveAttribute("referrerpolicy", "no-referrer");
  await expect(doc.locator("script,a,form,input,link,img,iframe")).toHaveCount(0);
  await expect(doc.locator("h1")).toHaveText("Tea ran low by Saturday");
  await expect(doc.locator("h1")).toHaveCSS("font-size", "32px");
  await expect(doc.getByText("₹240")).toHaveCSS("color", "rgb(17, 102, 76)");
  await expect(doc.locator("dl")).toHaveCSS("display", "grid");
  await expect(doc.locator("dl")).toHaveCSS("grid-template-columns", /^\S+ \S+ \S+$/);
  await expect(doc.getByRole("img", { name: chart }).locator("rect")).toHaveCount(2);
  await expect(doc.getByRole("cell", { name: "12" })).toHaveCSS("text-align", "right");
  await frame.screenshot({ path: info.outputPath("stock-desktop.png") });
  await viewer.getByRole("button", { name: "Explore tables" }).click();
  await dialog.getByRole("searchbox").fill("rice");
  await expect(dialog.getByRole("row")).toHaveCount(2);
  await expect(dialog.getByRole("row").last()).toContainText("Rice");
  await dialog.getByRole("button", { name: "Close" }).click();

  await page.evaluate(() => {
    window.print = () => window.dispatchEvent(new Event("beforeprint"));
  });
  await page.getByRole("button", { name: "Print / Save PDF" }).click();
  const paper = page.locator("[data-dashboard-print]");
  await expect(paper).toContainText(chart);
  await expect(paper).toContainText("Monday’s order");
  await expect(paper.locator("style, script, svg, [style]")).toHaveCount(0);
  await page.evaluate(() => window.dispatchEvent(new Event("afterprint")));
  await expect(paper).toHaveCount(0);

  const read = () => app.call("dashboards.get", { id: board.id }, ws) as Promise<Dashboard>;
  const saved = await read();
  const report = saved.pages[1]!;
  const update = {
    id: board.id,
    version: saved.version,
    page: report.id,
    title: report.title,
    format: "html",
    body: shop,
  };
  await doc.locator("body").evaluate((el) => {
    el.dataset.reading = "Monday";
    el.ownerDocument.getSelection()!.selectAllChildren(el.querySelector("h1")!);
  });
  await expect(app.call("dashboards.report_save", { ...update, body: broken }, ws)).rejects.toThrow(
    /Check style rule 5/,
  );
  expect(await read()).toEqual(saved);
  expect(await app.call("dashboards.report_save", update, ws)).toEqual(saved);
  await page.getByRole("button", { name: "Refresh dashboard" }).click();
  await app.call(
    "dashboards.report_save",
    {
      id: board.id,
      version: saved.version,
      title: "Opening list",
      format: "markdown",
      body: "## Before opening\n\n- [x] Count tea\n- [ ] Check for unopened cartons\n\nItem | Order\n:--- | ---:\nTea | 12",
    },
    ws,
  );
  await expect(viewer).toContainText("Version 3");
  await expect(doc.locator("body")).toHaveAttribute("data-reading", "Monday");
  expect(await doc.locator("body").evaluate((el) => el.ownerDocument.getSelection()?.toString())).toBe(
    "Tea ran low by Saturday",
  );
  await page.reload();
  await expect(doc.getByRole("img", { name: chart })).toBeVisible();
  await page.getByRole("radio", { name: "Opening list" }).click();
  await expect(doc.getByText("☑ Count tea")).toBeVisible();
  await expect(doc.getByRole("cell", { name: "12" })).toHaveCSS("text-align", "right");
  await page.reload();
  await expect(doc.getByText("☐ Check for unopened cartons")).toBeVisible();
  await page.getByRole("radio", { name: "Stock for Monday" }).click();
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(doc.locator("h1")).toHaveCSS("font-size", "26px");
  await expect(doc.locator("dl")).toHaveCSS("grid-template-columns", /^\S+$/);
  await expect(doc.getByRole("table")).toContainText("Monday’s order");
  await expect
    .poll(() => doc.locator("html").evaluate((el) => el.scrollWidth <= el.clientWidth))
    .toBeTruthy();
  await frame.screenshot({ path: info.outputPath("stock-phone.png") });
  expect(attempts).toEqual([]);
});

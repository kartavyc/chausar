import { readFile } from "node:fs/promises";
import type { Dashboard } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`open, check and reuse one shop report in ${hi ? "Hindi" : "English"} on desktop`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Tara Paper Shop");
    const board = (await app.call(
      "dashboards.save",
      {
        title: "Paper shop",
        pages: [
          {
            title: "Staff",
            widgets: [{ kind: "text", title: "Internal", options: { text: "Private stocktake" } }],
          },
        ],
      },
      ws,
    )) as Dashboard;
    const title = hi ? "बिक्री का हिसाब" : "Sales check";
    const old = "<h2>दिसंबर</h2>\n<p>₹85</p>";
    const target = { id: board.id, version: board.version, title, format: "html", body: old };
    const first = (await app.call("dashboards.report_save", target, ws)) as Dashboard;
    const tab = first.pages[1]!.id!;
    const body =
      '<h2>दिसंबर</h2>\n<p style="display:none; background:url(/api/report-trap)" onclick="discard()">₹90</p>' +
      '<svg viewBox="0 0 10 10"><title>Tea orders</title><rect width="2" height="4"/></svg>' +
      "<table><tr><th>Item</th><th>रकम</th></tr><tr><td>=Tea</td><td>₹1,20,000</td></tr><tr><td>Tea</td><td>₹99,000</td></tr><tr><td>Paper</td><td>₹90</td></tr></table>";
    const latest = (await app.call(
      "dashboards.report_save",
      { ...target, version: first.version, page: tab, body },
      ws,
    )) as Dashboard;
    const read = () => app.call("dashboards.get", { id: board.id }, ws) as Promise<Dashboard>;
    await desktopComputers(page, app, ws, []);
    const attempts: string[] = [];
    await page.route("**/api/report-trap", async (route) => {
      attempts.push(route.request().url());
      await route.abort();
    });
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto("http://tauri.localhost/dashboards");
    const library = page.getByRole("region", { name: hi ? "सेव किए डैशबोर्ड" : "Saved dashboards" });
    await library.getByRole("button", { name: hi ? /सिर्फ़ रिपोर्ट/ : /Reports only/ }).click();
    const search = library.getByRole("searchbox");
    await search.fill("stocktake");
    await expect(library.getByRole("link")).toHaveCount(0);
    await search.fill(title);
    await library.getByRole("link", { name: new RegExp(title) }).click();
    await expect(page).toHaveURL("http://tauri.localhost/dashboards/" + board.id + "?page=" + tab);
    const viewer = page.getByRole("region", { name: hi ? "रिपोर्ट पेज" : "Report page" });
    await expect(viewer).toContainText(hi ? "सजावट की सेटिंग (2)" : "Style settings (2)");
    await expect(viewer.locator("iframe")).toHaveAttribute("sandbox", "");
    await expect(viewer.frameLocator("iframe").locator("p")).toHaveText("₹90");
    const dialog = page.getByRole("dialog");
    await viewer.getByRole("button", { name: hi ? "पाठ के रूप में पढ़ें" : "Read as text" }).click();
    const download = dialog.getByRole("button", {
      name: hi ? "रिपोर्ट का पाठ डाउनलोड करें" : "Download report text",
    });
    await dialog.getByRole("searchbox").fill("Tea orders");
    await expect(dialog).not.toContainText("₹90");
    await expect(download).toBeDisabled();
    await dialog.getByRole("searchbox").fill("");
    const textFile = page.waitForEvent("download");
    await download.click();
    const text = await readFile(await (await textFile).path(), "utf8");
    expect(text).toContain("₹90");
    expect(text).toContain("Tea orders");
    expect(text).not.toMatch(/stocktake|onclick|discard|report-trap|<svg/);
    await page.keyboard.press("Escape");
    await viewer.getByRole("button", { name: hi ? "तालिकाएँ देखें" : "Explore tables" }).click();
    await dialog.getByRole("searchbox").fill("Tea");
    await dialog.getByRole("button", { name: "रकम" }).click();
    const csvFile = page.waitForEvent("download");
    await dialog.getByRole("button", { name: /CSV/ }).click();
    const csv = await readFile(await (await csvFile).path(), "utf8");
    expect(csv).toContain('"Tea","₹99,000"\r\n"\'=Tea","₹1,20,000"');
    expect(csv).not.toContain("Paper");
    await page.keyboard.press("Escape");
    await viewer.getByRole("button", { name: hi ? "संस्करणों की तुलना करें" : "Compare versions" }).click();
    await dialog.getByRole("button", { name: hi ? "पिछला संस्करण" : "Previous version" }).click();
    await expect(dialog).toContainText("₹85");
    await expect(dialog).toContainText("₹90");
    await expect(dialog.locator("iframe,svg[viewBox='0 0 10 10'],[onclick]")).toHaveCount(0);
    await dialog
      .getByRole("button", { name: hi ? "संस्करण 2 की प्रति बनाएँ" : "Start a copy of version 2" })
      .click();
    await expect(dialog.getByLabel(hi ? "रिपोर्ट का मूल पाठ" : "Report source")).toHaveValue(old);
    await dialog.getByRole("button", { name: hi ? "रिपोर्ट का पूर्वावलोकन देखें" : "Preview report" }).click();
    expect(await read()).toEqual(latest);
    await dialog.getByRole("button", { name: hi ? "रिपोर्ट सहेजें" : "Save report" }).click();
    await expect(viewer.frameLocator("iframe").locator("p")).toHaveText("₹85");
    const saved = await read();
    expect(saved.pages.slice(0, 2)).toEqual(latest.pages);
    expect(saved.pages[2]?.widgets?.[0]?.options).toMatchObject({ body: old, author: "owner" });
    expect(attempts).toEqual([]);
  });
}

test("a shop owner checks a changed period again before saving the corrected report", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paper ledger");
  const board = (await app.call("dashboards.from_template", { template: "money" }, ws)) as Dashboard;
  const day = "2026-03-31";
  const expense = (amount_minor: number, description: string) =>
    app.call("money.expense_record", { description, amount_minor, currency: "INR", spent_on: day }, ws);
  await expense(1000050, "Paper batch");
  await desktopComputers(page, app, ws, []);
  await page.goto("http://tauri.localhost/dashboards/" + board.id);
  await page.getByRole("button", { name: "Add report" }).click();
  const editor = page.getByRole("dialog", { name: "Add report" });
  await editor.getByRole("button", { name: "Business figures" }).click();
  const period = async () => {
    await editor.getByText("Choose report dates").click();
    await editor.getByLabel("First day").fill(day);
    await expect(editor.getByText("Choose both dates in order.")).toBeVisible();
    await editor.getByLabel("Last day").fill(day);
  };
  await period();
  await editor.getByRole("button", { name: "Insert these figures in the report" }).click();
  await editor.getByRole("button", { name: "Preview report" }).click();
  await expect(editor.frameLocator("iframe").locator("body")).toContainText("₹10,000.50");
  await expense(10000, "Freight");
  await editor.getByRole("button", { name: "Save report" }).click();
  await expect(editor.getByRole("alert")).toContainText("source records changed");
  const read = () => app.call("dashboards.get", { id: board.id }, ws) as Promise<Dashboard>;
  expect((await read()).version).toBe(board.version);
  await editor.getByRole("button", { name: "Check Money figures" }).click();
  await period();
  await expect(editor.getByRole("button", { name: /Expenses.*10,100/ })).toBeVisible();
  await editor.getByRole("button", { name: "Replace the figures shown above" }).click();
  await editor.getByRole("button", { name: "Preview report" }).click();
  await editor.getByRole("button", { name: "Save report" }).click();
  const saved = page.getByRole("region", { name: "Report page" }).frameLocator("iframe").locator("body");
  await expect(saved).toContainText("₹10,100.50");
  await expect(saved).toContainText("Source records · 2");
  await expect(saved).not.toContainText(/Paper batch|Freight|10,000/);
});

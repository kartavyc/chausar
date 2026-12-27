import type { Dashboard } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

test("default figures fill the presentation while custom placement stays put", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Juniper office");
  const total = { kind: "stat", title: "All leads", query: { type: "lead" } };
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Sales today",
      pages: [
        { title: "Counter", widgets: [total] },
        { title: "Positioned", widgets: [{ ...total, id: "fixed", layout: { x: 5, y: 1, w: 6, h: 2 } }] },
        {
          title: "With context",
          widgets: [
            { ...total, id: "with-note" },
            { kind: "text", title: "Today", options: { text: "Includes walk-ins." } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const board = page.getByRole("region", { name: "All leads" });
  const number = board.getByText("0", { exact: true });
  await expect(number).toBeVisible();
  expect(await number.evaluate((el) => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(24);
  await page.getByRole("button", { name: "Full screen" }).click();
  const show = page.getByRole("dialog", { name: "Dashboard presentation" });
  const cell = show.getByRole("region", { name: "All leads" });
  const size = async () => cell.locator("p").evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
  const restore = show.getByRole("button", { name: "Use board layout" });
  await expect(restore).toBeVisible();
  await expect(cell).toContainText("0");
  expect(await size()).toBeGreaterThan(100);
  await page.screenshot({ path: info.outputPath("zero.png"), animations: "disabled" });
  await restore.press("Enter");
  const enlarge = show.getByRole("button", { name: "Enlarge figures" });
  await expect(enlarge).toBeVisible();
  expect(await size()).toBeLessThan(40);
  await enlarge.press("Enter");
  await expect(restore).toBeVisible();
  await app.call("objects.create", { type: "lead", fields: { name: "Confidential test account" } }, ws);
  await expect(cell).toContainText("1");
  await expect(show).not.toContainText("Confidential test account");
  await show.getByRole("button", { name: "Next page" }).press("Enter");
  await expect(show).toContainText("Positioned");
  await expect(cell).toContainText("1");
  await expect(restore).toHaveCount(0);
  expect(await cell.evaluate((el) => getComputedStyle(el).gridColumnStart)).toBe("6");
  await page.screenshot({ path: info.outputPath("positioned.png"), animations: "disabled" });
  await page.keyboard.press("ArrowRight");
  await expect(show).toContainText("Includes walk-ins.");
  await expect(restore).toHaveCount(0);
  await expect(app.call("dashboards.get", { id: d.id }, ws)).resolves.toMatchObject({
    version: d.version,
    pages: d.pages,
  });
});

const minor = -873450003452104;
const label = "Net estimate after incentives, property maintenance and all other adjustments";
const hindiLabel = "प्रोत्साहन, रखरखाव और अन्य सभी समायोजन के बाद अनुमानित रकम";
async function twoStats(app: Stage, ws: string, hindi: boolean) {
  await app.call(
    "objects.type_save",
    {
      name: "estimate",
      title: "Estimate",
      plural: "Estimates",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "amount", title: "Amount", kind: "money" },
      ],
    },
    ws,
  );
  await app.call(
    "objects.create",
    { type: "estimate", fields: { name: "Private estimate", amount: { currency: "INR", minor } } },
    ws,
  );
  return (await app.call(
    "dashboards.save",
    {
      title: hindi ? "बिक्री का अनुमान" : "Sales projections",
      pages: [
        {
          title: "Estimates",
          widgets: [
            {
              kind: "stat",
              title: hindi ? hindiLabel : label,
              query: {
                type: "estimate",
                measures: [{ fn: "sum", field: "amount", as: "total" }],
                group_by: [],
              },
            },
            { kind: "stat", title: "All leads", query: { type: "lead" } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
}

for (const hindi of [false, true]) {
  test(
    "readable negative currency and long labels in " + (hindi ? "narrow Hindi" : "desktop English"),
    async ({ app, page }, info) => {
      const ws = await app.workspace(hindi ? "उत्तर कार्यालय" : "Juniper estimates");
      const d = await twoStats(app, ws, hindi);
      if (hindi) {
        await page.setViewportSize({ width: 390, height: 844 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
        );
      }
      await app.open(page, "/dashboards/" + d.id + "?live=1&workspace=" + ws, ws);
      const show = page.getByRole("dialog", { name: hindi ? "डैशबोर्ड की प्रस्तुति" : "Dashboard presentation" });
      const first = show.getByRole("region", { name: hindi ? hindiLabel : label });
      const amount = new Intl.NumberFormat(hindi ? "hi-IN" : "en-IN", {
        style: "currency",
        currency: "INR",
      }).format(minor / 100);
      await expect(first).toContainText(amount);
      const restore = show.getByRole("button", { name: hindi ? "बोर्ड का लेआउट दिखाएँ" : "Use board layout" });
      await expect(restore).toBeVisible();
      await expect(show).not.toContainText("Private estimate");
      await page.screenshot({
        path: info.outputPath(hindi ? "hindi.png" : "pair.png"),
        animations: "disabled",
      });
      const cards = show.getByRole("region");
      await expect(cards).toHaveCount(2);
      const rects = await cards.evaluateAll((els) =>
        els.map((el) => {
          const { x, y, width, height } = el.getBoundingClientRect();
          return {
            x,
            y,
            width,
            height,
            dimensions: [el, ...el.querySelectorAll("p,h2")].map((e) => [
              e.tagName,
              e.clientWidth,
              e.scrollWidth,
              e.clientHeight,
              e.scrollHeight,
            ]),
            overflow: [el, ...el.querySelectorAll("p,h2")].some(
              (e) => e.scrollWidth > e.clientWidth + 1 || e.scrollHeight > e.clientHeight + 1,
            ),
          };
        }),
      );
      const [a, b] = rects;
      expect(a!.overflow || b!.overflow, JSON.stringify(rects)).toBe(false);
      if (hindi) expect(b!.y).toBeGreaterThanOrEqual(a!.y + a!.height);
      else expect(b!.x).toBeGreaterThanOrEqual(a!.x + a!.width);
      expect(b!.y + b!.height).toBeLessThanOrEqual(page.viewportSize()!.height);
      const number = first.getByText(amount, { exact: true });
      const style = await number.evaluate((el) => ({
        font: parseFloat(getComputedStyle(el).fontSize),
        height: el.clientHeight,
      }));
      expect(style.font).toBeGreaterThanOrEqual(18);
      expect(style.height).toBeLessThan(style.font * 1.6);
      await restore.click();
      await expect(first).toContainText(amount);
      await expect(first.getByRole("heading")).toHaveText(hindi ? hindiLabel : label);
      for (const el of [first.getByRole("heading"), number]) {
        const fits = await el.evaluate(
          (e) => e.scrollWidth <= e.clientWidth + 1 && e.scrollHeight <= e.clientHeight + 1,
        );
        expect(fits).toBe(true);
      }
      await page.screenshot({ path: info.outputPath("grid.png"), animations: "disabled" });
      await show.getByRole("button", { name: hindi ? "आँकड़े बड़े करें" : "Enlarge figures" }).click();
      await expect(restore).toBeVisible();
      await app.call(
        "objects.create",
        {
          type: "estimate",
          fields: { name: "Another private estimate", amount: { currency: "USD", minor: 25 } },
        },
        ws,
      );
      await expect(first).toContainText("USD");
      await expect(first).toContainText("INR");
      await expect(restore).toHaveCount(0);
    },
  );
}

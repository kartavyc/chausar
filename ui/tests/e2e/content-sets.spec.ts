import AxeBuilder from "@axe-core/playwright";
import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";

type Design = {
  id: string;
  parent_id?: string;
  body: { slots: { headline: string; subline: string }; preset: string; template: string; steps: unknown[] };
};

test("one brief makes four editable projects, downloadable at their exact sizes", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Lal Studio");
  await app.open(page, "/content", ws);
  const brief = "Saturday concert in the garden";
  await page.getByRole("textbox", { name: "Headline", exact: true }).fill(brief);
  await page.getByRole("textbox", { name: "Line under it" }).fill("Music starts at six");
  await page.getByRole("radio", { name: "Orbit" }).click();
  await page.getByRole("button", { name: "More sizes" }).click();
  const modal = page.getByRole("dialog");
  await expect(modal.getByRole("checkbox", { checked: true })).toHaveCount(4);
  await expect(modal.locator("img")).toHaveCount(4);
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
  await page.screenshot({ path: info.outputPath("sizes.png") });
  await modal.getByRole("button", { name: "Save and export" }).click();
  await expect(modal.getByRole("heading", { name: "Saved designs" })).toBeVisible();
  const downloads = modal.getByRole("button", { name: "Download" });
  await expect(downloads).toHaveCount(4, { timeout: 60_000 });
  await page.screenshot({ path: info.outputPath("saved.png") });
  const dimensions = [
    [1080, 1350],
    [1080, 1080],
    [1080, 1920],
    [1200, 627],
  ];
  for (const [index, size] of dimensions.entries()) {
    const [download] = await Promise.all([page.waitForEvent("download"), downloads.nth(index).click()]);
    const png = await readFile(await download.path());
    expect(png.subarray(1, 4).toString()).toBe("PNG");
    expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual(size);
  }
  await modal.getByRole("button", { name: "Done", exact: true }).click();
  await page.reload();
  const recent = page.getByRole("region", { name: "Recent projects" });
  await expect(recent.getByRole("button")).toHaveCount(4);
  await expect(page.getByRole("img", { name: "Design preview" })).toBeVisible();
  await recent.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("recent.png") });
  await recent.getByRole("button", { name: /1200 × 627/ }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  await expect(page.getByRole("textbox", { name: "Headline", exact: true })).toHaveValue(brief);
  const id = new URL(page.url()).pathname.split("/").pop();
  const design = (await app.call("content.project_get", { id }, ws)) as Design;
  expect(design.parent_id).toBeTruthy();
  expect(design.body).toMatchObject({
    preset: "linkedin_landscape",
    template: "orbit",
    slots: { headline: brief, subline: "Music starts at six" },
  });
  expect(design.body.steps.length).toBeGreaterThan(5);
  const previews = page.locator('[aria-busy="false"] img[alt^="Preview of"]');
  await expect(previews.first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("reopened.png") });
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});
test("a single PNG saves directly and closing the window keeps the queued export", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Common Ground");
  await app.open(page, "/content", ws);
  await page.getByRole("radio", { name: "Bloom", exact: true }).click();
  const save = page.getByRole("button", { name: "Save PNG" });
  await expect(save).toHaveAttribute("aria-disabled", "true");
  await page.getByRole("textbox", { name: "Headline", exact: true }).fill("संगीत की शाम");
  await page.getByRole("textbox", { name: "Line under it" }).fill("शनिवार शाम छह बजे");
  await expect(page.locator('[aria-busy="false"] img[alt="Design preview"]')).toBeVisible();
  await page.screenshot({ path: info.outputPath("bloom.png") });
  await save.click();
  const modal = page.getByRole("dialog", { name: "Saved designs" });
  await modal.getByRole("button", { name: "Done", exact: true }).click();
  await page.reload();
  await expect
    .poll(async () => ((await app.call("content.assets", {}, ws)) as { total: number }).total, {
      timeout: 20_000,
    })
    .toBe(1);
  expect(await app.call("content.projects", {}, ws)).toHaveLength(1);
});

test("the Hindi studio works with arrow keys and keeps its previews in a narrow dark window", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("लाल स्टूडियो");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.addInitScript(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await app.open(page, "/content", ws);
  const first = page.getByRole("radio", { name: "क्षितिज", exact: true });
  await first.focus();
  await first.press("ArrowRight");
  await expect(page.getByRole("radio", { name: "कक्षा", exact: true })).toBeChecked();
  await page.getByRole("textbox", { name: "हेडलाइन", exact: true }).fill("फूलों का उत्सव");
  await expect(page.locator('[aria-busy="false"] img[alt]')).toBeVisible();
  await page.screenshot({ path: info.outputPath("compact.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const check = await new AxeBuilder({ page })
    .include("#page-scroll")
    .withTags(["wcag2a", "wcag2aa"])
    .analyze();
  expect(check.violations.map((v) => ({ id: v.id, nodes: v.nodes.map((n) => n.target) }))).toEqual([]);
  await page.getByRole("button", { name: "और आकार" }).click();
  const popup = page.getByRole("dialog");
  await expect(popup.locator("img")).toHaveCount(4);
  await page.screenshot({ path: info.outputPath("compact-sizes.png") });
  await page.keyboard.press("Escape");
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
});

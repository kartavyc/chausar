import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("preview a quote, move text, keep edits in the saved design and download the exported image", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Riverbend Studio");
  await app.open(page, "/content", ws);
  await page.getByRole("radio", { name: "Quote", exact: true }).click();
  await page.getByRole("textbox", { name: "Quote", exact: true }).fill("A little more light");
  await page.getByRole("textbox", { name: "Who said it" }).fill("Studio notes");
  await page.getByRole("radio", { name: "Square", exact: true }).click();
  const img = page.getByRole("img", { name: "Design preview" });
  await expect
    .poll(() => img.evaluate((n: HTMLImageElement) => n.naturalWidth === 800 && n.naturalHeight === 800))
    .toBeTruthy();
  await page.screenshot({ path: info.outputPath("welcome.png") });
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
  await page.getByRole("button", { name: "Continue to design" }).click();
  await page.getByRole("button", { name: "Make the design" }).click();
  await page.getByRole("button", { name: "Add text", exact: true }).click();
  await page.getByRole("textbox", { name: "Text", exact: true }).fill("Design week");
  const handle = page.getByRole("button", { name: "Move layer", exact: true });
  await handle.click();
  await handle.press("ArrowRight");
  await expect(handle).toHaveAttribute("style", /left: 11%/);
  await page.getByRole("form", { name: "Words and photo" }).getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Version 2").first()).toBeVisible();
  const id = new URL(page.url()).pathname.split("/").pop();
  const doc = (await app.call("content.project_get", { id }, ws)) as { body: { steps: unknown[] } };
  expect(doc.body.steps.at(-1)).toMatchObject({ op: "text", text: "Design week", rect: { x: 0.11 } });
  await page.getByRole("button", { name: "Make a file" }).click();
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Download", exact: true }).click(),
  ]);
  expect(download.suggestedFilename()).toMatch(/\.png$/i);
  expect(await download.failure()).toBeNull();
  await page.getByRole("textbox", { name: "Other quotes" }).fill("A different idea");
  await page.getByRole("button", { name: "Make them" }).click();
  await expect.poll(async () => ((await app.call("content.projects", {}, ws)) as unknown[]).length).toBe(2);
  const copies = (await app.call("content.projects", {}, ws)) as { id: string }[];
  expect(
    await app.call("content.project_get", { id: copies.find((c) => c.id !== id)!.id }, ws),
  ).toMatchObject({ body: { slots: { quote: "A different idea" } } });
});
test("open an original, tag, search, archive and restore it", async ({ app, page }) => {
  const ws = await app.workspace("Daybreak");
  await picture(app.call, ws, "first.png", 24);
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "Open first.png" }).click();
  await expect(page.getByRole("dialog").locator("img")).toHaveAttribute("src", /^blob:/);
  await page.getByLabel("Tags separated by commas").fill("trial, homes");
  await page.getByRole("dialog").getByRole("button", { name: "Save" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const search = page.getByRole("textbox", { name: "Search files and tags" });
  await search.fill("homes");
  await expect(search).toHaveValue("homes");
  await page.getByRole("button", { name: "Open first.png" }).click();
  await page.getByRole("button", { name: "Archive", exact: true }).click();
  await expect(page.getByText("No matching files")).toBeVisible();
  await page.getByLabel("Include archived").check();
  await page.getByRole("button", { name: "Restore" }).click();
  await expect(page.getByRole("button", { name: "Open first.png" })).toBeVisible();
});

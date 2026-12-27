import { expect, test } from "./fixtures";
import { png } from "./pictures";

test("a first post needs no files and carries its words into the editable project", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Lal Studio");
  await app.open(page, "/content", ws);
  const headline = page.getByRole("textbox", { name: "Headline" });
  await expect(headline).toBeVisible();
  const preview = page.getByRole("img", { name: "Design preview" });
  await expect(preview).toBeVisible();
  const previous = await preview.getAttribute("src");
  await page.screenshot({ path: info.outputPath("studio-welcome.png") });
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.getByRole("button", { name: "Continue to design" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("studio-mobile.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1280, height: 800 });
  await headline.fill("Saturday concert in the garden");
  // The previous frame remains on screen while the new one renders.
  await expect.poll(() => preview.getAttribute("src")).not.toBe(previous);
  await expect(page.getByText("Updating preview")).toHaveCount(0);
  await preview.evaluate((img) => (img as HTMLImageElement).decode());
  await page.screenshot({ path: info.outputPath("studio.png") });
  const next = page.getByRole("button", { name: "Continue to design" });
  await next.click();
  const create = page.getByRole("dialog", { name: "New design" });
  await expect(create.getByLabel("Headline")).toHaveValue("Saturday concert in the garden");
  await create.getByRole("button", { name: "Cancel" }).click();
  await expect(next).toBeFocused();
  await expect(headline).toHaveValue("Saturday concert in the garden");
  await headline.press("Enter");
  await expect(create).toBeVisible();
  await create.getByRole("button", { name: "Make the design" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop();
  await expect(app.call("content.project_get", { id }, ws)).resolves.toMatchObject({
    body: { slots: { headline: "Saturday concert in the garden" } },
  });
});

test("a photo can be added from inside a new design without losing the headline", async ({ app, page }) => {
  const ws = await app.workspace("Terrace Studio");
  await app.open(page, "/content", ws);
  await page.getByRole("radio", { name: "Photo", exact: true }).click();
  await page.getByRole("textbox", { name: "Headline" }).fill("On the terrace");
  await page.getByRole("button", { name: "Continue to design" }).click();
  const d = page.getByRole("dialog", { name: "New design" });
  const picked = page.waitForEvent("filechooser");
  await d.getByRole("button", { name: "Add photos" }).click();
  await (
    await picked
  ).setFiles({ name: "terrace.png", mimeType: "image/png", buffer: Buffer.from(png(), "base64") });
  await d.getByRole("checkbox", { name: "terrace.png" }).click();
  await expect(d.getByLabel("Headline")).toHaveValue("On the terrace");
  await d.getByRole("button", { name: "Make the design" }).click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
});

test("creative shortcuts open the chosen tools without spending or connecting", async ({ app, page }) => {
  const ws = await app.workspace("Room Studio");
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "Voiceover" }).click();
  const voice = page.getByRole("dialog", { name: "Make with AI" });
  await expect(voice.getByLabel("The words to say")).toBeVisible();
  await voice.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Plan a campaign" }).click();
  await page.getByRole("dialog", { name: "New campaign" }).getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Connect Atria" }).click();
  const server = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(server.locator('input[value="https://api.tryatria.com/mcp"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Connect Higgsfield" }).click();
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText("Higgsfield");
  await expect(app.call("content.generations", {}, ws)).resolves.toEqual([]);
  await expect(app.call("mcp.list", {}, ws)).resolves.toEqual([]);
});

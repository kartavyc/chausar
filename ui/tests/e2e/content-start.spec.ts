import { expect, test } from "./fixtures";
import { picture, png } from "./pictures";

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
  const tools = page.getByRole("button", { name: "More tools" });
  await expect(page.getByRole("button", { name: "Voiceover" })).toHaveCount(0);
  await tools.press("Enter");
  await page.getByRole("button", { name: "Voiceover" }).click();
  const voice = page.getByRole("dialog", { name: "Make with AI" });
  await expect(voice.getByLabel("The words to say")).toBeVisible();
  await voice.getByRole("button", { name: "Cancel" }).click();
  await expect(tools).toBeFocused();
  await page.getByRole("button", { name: "Plan a campaign" }).click();
  await page.getByRole("dialog", { name: "New campaign" }).getByRole("button", { name: "Cancel" }).click();
  await tools.click();
  await page.getByRole("button", { name: "Connect Atria" }).click();
  const server = page.getByRole("dialog", { name: "Add a tool server" });
  await expect(server.locator('input[value="https://api.tryatria.com/mcp"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await tools.click();
  await page.getByRole("button", { name: "Connect Higgsfield" }).click();
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText("Higgsfield");
  await expect(app.call("content.generations", {}, ws)).resolves.toEqual([]);
  await expect(app.call("mcp.list", {}, ws)).resolves.toEqual([]);
});

test("switch between a draft, the post calendar and library, then resume an unexported reel", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Pottery shop");
  const source = await picture(app.call, ws, "kiln.png");
  const reel = (await app.call(
    "content.video_create",
    {
      title: "Opening the kiln",
      preset: "instagram_story",
      asset_ids: [source],
      seconds_per_picture: 3,
    },
    ws,
  )) as { id: string };
  await page.setViewportSize({ width: 1024, height: 768 });
  await app.open(page, "/content", ws);
  const nav = page.getByRole("radiogroup", { name: "Show", exact: true });
  await expect(nav.getByRole("radio")).toHaveCount(4);
  const create = nav.getByRole("radio", { name: "Create" });
  await expect(create).toBeChecked();
  const headline = page.getByRole("textbox", { name: "Headline", exact: true });
  await headline.fill("New pots this Saturday");
  const video = page.getByRole("button", { name: "Reel or video" });
  await video.press("Enter");
  await expect(page.getByRole("dialog", { name: "New video" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(video).toBeFocused();
  await create.press("ArrowRight");
  await expect(nav.getByRole("radio", { name: "Scheduled posts" })).toBeChecked();
  await expect(page.getByRole("button", { name: "Write a post" })).toBeVisible();
  await page.getByRole("button", { name: "Previous month" }).click();
  await expect(page).toHaveURL(/month=\d{4}-\d{2}/);
  const month = new URL(page.url()).searchParams.get("month");
  await nav.getByRole("radio", { name: "Library" }).click();
  await expect(page.getByRole("button", { name: "Open kiln.png" })).toBeVisible();
  const library = page.getByRole("combobox", { name: "Library", exact: true });
  await library.click();
  await page.getByRole("option", { name: "Generations" }).click();
  await expect(page.getByText("Nothing generated yet")).toBeVisible();
  await library.click();
  await page.getByRole("option", { name: "Projects" }).click();
  await expect(page.getByRole("button", { name: "Opening the kiln" })).toBeVisible();
  await nav.getByRole("radio", { name: "Brand" }).click();
  await expect(page.getByRole("heading", { name: "Brand kits" })).toBeVisible();
  await nav.getByRole("radio", { name: "Scheduled posts" }).click();
  expect(new URL(page.url()).searchParams.get("month")).toBe(month);
  await create.click();
  await expect(headline).toHaveValue("New pots this Saturday");
  const recent = page.getByRole("region", { name: "Recent projects" });
  const resume = recent.getByRole("button", { name: /Opening the kiln/ });
  await expect(resume).toContainText("Version 1");
  await expect(resume.getByRole("img", { name: "Source clip" })).toBeVisible();
  await recent.getByRole("link", { name: "All projects" }).click();
  await expect(library).toContainText("Projects");
  await page.goBack();
  await expect(headline).toHaveValue("New pots this Saturday");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(resume).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await resume.press("Enter");
  await expect(page).toHaveURL(app.url + "/content/projects/" + reel.id);
  await expect(page.getByRole("button", { name: "Edit brief" })).toBeVisible();
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
  expect(await app.call("content.projects", {}, ws)).toHaveLength(1);
});

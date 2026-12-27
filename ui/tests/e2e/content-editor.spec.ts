import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("a local design can be styled, undone, recovered and safely saved as a copy after a concurrent edit", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Sunset Press");
  await picture(app.call, ws, "cover.png", 60);
  const original = (await app.call(
    "content.design_from_template",
    {
      template: "announcement",
      title: "Studio evening",
      slots: { headline: "Open studio", subline: "Friday from 6 pm" },
      preset: "instagram_square",
    },
    ws,
  )) as { id: string; body: Record<string, unknown> };
  const id = original.id;
  await app.open(page, "/content/projects/" + id, ws);
  const form = page.getByRole("form", { name: "Words and photo" });
  await form.getByRole("button", { name: "Edit layer 3" }).click();
  await form.getByRole("radio", { name: "Centre", exact: true }).click();
  await form.getByRole("checkbox", { name: "Uppercase" }).check();
  await form.getByRole("button", { name: "Resize layer" }).press("ArrowLeft");
  await expect(form.getByRole("button", { name: "Move layer", exact: true })).toHaveAttribute(
    "style",
    /width: 84/,
  );
  await form.getByRole("button", { name: "Add shape" }).click();
  await form.getByRole("radio", { name: "Ellipse" }).click();
  await form.getByRole("slider", { name: "Opacity" }).press("ArrowLeft");
  await form.getByRole("button", { name: "Undo", exact: true }).click();
  await expect(form.getByRole("slider", { name: "Opacity" })).toHaveValue("100");
  await form.getByRole("button", { name: "Redo", exact: true }).click();
  await expect(form.getByRole("slider", { name: "Opacity" })).toHaveValue("99");
  await form.getByRole("button", { name: "Duplicate layer" }).click();
  await form.getByRole("button", { name: "Remove layer" }).click();
  await form.getByRole("button", { name: "Add gradient" }).click();
  await form.getByRole("slider", { name: "Angle" }).press("ArrowLeft");
  await form.getByRole("button", { name: "Add an image" }).click();
  const popup = page.getByRole("dialog", { name: "Add an image" });
  await popup.getByRole("checkbox", { name: "cover.png" }).click();
  await popup.getByRole("button", { name: "Place image" }).click();
  await form.getByRole("button", { name: "Move back" }).click();
  await expect(form.getByRole("img", { name: /Preview of/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "Make a file" })).toHaveAttribute("aria-disabled", "true");
  await form.getByLabel("Headline").fill("Join the studio");
  await expect(form.getByText("Draft kept in this tab")).toBeVisible();
  await expect(form.locator('[aria-busy="false"] img').first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("layers.png") });
  await page.reload();
  await expect(form.getByText("Draft recovered in this tab")).toBeVisible();
  await expect(form.getByLabel("Headline")).toHaveValue("Join the studio");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(form.getByRole("img", { name: /Preview of/ })).toBeVisible();
  await page.screenshot({ path: info.outputPath("layers-mobile.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await app.call(
    "content.project_save",
    { id, version: 1, body: { ...original.body, slots: { headline: "Colleague edit" } } },
    ws,
  );
  await expect(form.getByText(/A newer version was saved/)).toBeVisible();
  await form.getByRole("button", { name: "Make a copy" }).click();
  await expect(page).not.toHaveURL(new RegExp(id));
  const copy = new URL(page.url()).pathname.split("/").pop();
  expect(await app.call("content.project_get", { id: copy }, ws)).toMatchObject({
    body: {
      slots: { headline: "Join the studio" },
      steps: expect.arrayContaining([
        expect.objectContaining({ op: "shape", shape: "ellipse", opacity: expect.closeTo(0.99) }),
        expect.objectContaining({ op: "gradient", angle: 89 }),
        expect.objectContaining({ op: "image", fit: "contain" }),
        expect.objectContaining({
          op: "text",
          style: expect.objectContaining({ align: "centre", uppercase: true }),
        }),
      ]),
    },
  });
  expect(await app.call("content.project_get", { id }, ws)).toMatchObject({
    body: { slots: { headline: "Colleague edit" } },
  });
});

test("the brief survives a chat and fills a campaign without spending", async ({ app, page }, info) => {
  const ws = await app.workspace("Northlight Studio");
  await app.open(page, "/content", ws);
  await page.getByRole("textbox", { name: "Headline" }).fill("Late night ceramics");
  await page.getByRole("textbox", { name: "Line under it" }).fill("Reserve a wheel");
  await page.getByRole("combobox", { name: "Creative task" }).click();
  await page.getByRole("option", { name: "Short video script" }).click();
  await expect(page.getByRole("img", { name: "Design preview" })).toBeVisible();
  await expect(page.locator('[aria-busy="false"] img').first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("studio.png") });
  await page.getByRole("button", { name: "Start in chat" }).click();
  await expect(page).toHaveURL(/\/chat\//);
  const conversation_id = new URL(page.url()).pathname.split("/").pop();
  const messages = (await app.call("messages.list", { conversation_id }, ws)) as { text: string }[];
  expect(JSON.stringify(messages)).toContain("30-second video script");
  expect(JSON.stringify(messages)).toContain("Late night ceramics");
  await page.goto(app.url + "/content");
  await expect(page.getByRole("textbox", { name: "Headline" })).toHaveValue("Late night ceramics");
  await page.getByRole("button", { name: "Plan a campaign" }).click();
  const dialog = page.getByRole("dialog", { name: "New campaign" });
  await expect(dialog.getByLabel("What it is for")).toHaveValue("Late night ceramics");
  await expect(dialog.getByLabel("Offer")).toHaveValue("Reserve a wheel");
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 390, height: 844 });
  await page.getByRole("button", { name: "All layouts" }).click();
  await expect(page.getByRole("combobox", { name: "Layout" })).toBeVisible();
  await expect(page.getByRole("img", { name: "Design preview" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("studio-mobile.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
  expect(await app.call("content.generations", {}, ws)).toEqual([]);
});

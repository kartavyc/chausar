import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("recover covered words, lock the photo and check the draft before saving", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Local studio");
  await picture(app.call, ws, "poster.png", 30);
  const project = (await app.call(
    "content.design_from_template",
    {
      template: "announcement",
      title: "Open studio",
      slots: { headline: "Friday evening", subline: "See the new collection" },
      preset: "instagram_square",
    },
    ws,
  )) as { id: string };
  await app.open(page, "/content/projects/" + project.id, ws);
  const form = page.getByRole("form", { name: "Words and photo" });
  const choose = (name: string) => form.getByRole("button", { name, exact: true });
  const list = form.getByRole("list", { name: "Layer order" });
  await choose("Add an image").click();
  const add = page.getByRole("dialog", { name: "Add an image" });
  await add.getByRole("checkbox", { name: "poster.png" }).click();
  await add.getByRole("button", { name: "Place image" }).click();
  await expect(list.getByRole("listitem").first()).toContainText("Photo");
  await choose("Move photo behind text").click();
  const order = async () => await list.getByRole("listitem").allTextContents();
  const lower = await order();
  expect(lower.indexOf("Friday evening")).toBeLessThan(lower.indexOf("Photo"));
  expect(lower.indexOf("Friday evening")).toBeGreaterThanOrEqual(0);
  await choose("Undo").click();
  await expect(list.getByRole("listitem").first()).toContainText("Photo");
  await choose("Redo").click();
  const photo = list.getByRole("listitem").filter({ hasText: "Photo" });
  await photo.getByRole("button", { name: /Lock layer/ }).click();
  await expect(choose("Move layer")).toBeHidden();
  await expect(choose("Remove layer")).toBeHidden();
  await list.getByRole("button", { name: "Friday evening" }).click();
  await choose("Move forward").click();
  await expect(list.getByRole("listitem").first()).toContainText("Friday evening");
  await expect(photo.getByRole("button", { name: /Unlock layer/ })).toBeVisible();
  await expect(form.locator('[aria-busy="false"] img').first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("stack.png") });
  await choose("Enlarge preview").click();
  const modal = page.getByRole("dialog", { name: "Design preview" });
  await expect(modal.getByRole("img", { name: /Preview of/ })).toBeVisible();
  await expect(modal.getByRole("button", { name: "Move layer" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.reload();
  await expect(form.getByText("Draft recovered in this tab")).toBeVisible();
  await expect(list.getByRole("listitem").first()).toContainText("Friday evening");
  await page.setViewportSize({ width: 390, height: 844 });
  await list.getByRole("button", { name: "Friday evening" }).click();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await choose("Save").click();
  const latest = async () =>
    (await app.call("content.project_get", { id: project.id }, ws)) as { body: { steps: { op: string }[] } };
  await expect
    .poll(async () => (await latest()).body.steps.map((s) => s.op).indexOf("image"))
    .toBeGreaterThanOrEqual(0);
  const steps = (await latest()).body.steps;
  expect(steps.at(-1)?.op).toBe("text");
  expect(steps.map((l) => l.op).indexOf("image")).toBeLessThan(steps.map((l) => l.op).indexOf("text"));
});

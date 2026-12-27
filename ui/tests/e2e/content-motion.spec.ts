import { expect, test } from "./fixtures";
import { picture } from "./pictures";
import type { ContentProject } from "../../src/contracts";
import type { Timeline } from "../../src/features/content/video-time";

test("preview titles, camera moves and logos without touching the saved cut or replacing another edit", async ({
  page,
  app,
}, info) => {
  test.setTimeout(100000);
  const ws = await app.workspace("Short clips");
  const a = await picture(app.call, ws, "opening.png", 40);
  await picture(app.call, ws, "logo.png", 185);
  const project = (await app.call(
    "content.video_create",
    { title: "Opening hours", asset_ids: [a], seconds_per_picture: 5, crossfade_ms: 0 },
    ws,
  )) as ContentProject;
  const id = project.id;
  const get = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  const track = async (kind: string) =>
    ((await get()).body as Timeline).tracks.find((tr) => tr.kind === kind)?.clips;
  await app.open(page, "/content/projects/" + id, ws);
  const preview = page.getByRole("region", { name: "Draft preview" });
  const press = (name: string) => preview.getByRole("button", { name, exact: true }).click();
  const panel = page.getByRole("dialog");
  const proof = panel.getByRole("img", { name: "Preview before saving" });
  const apply = panel.getByRole("button", { name: "Apply to video" });
  const commit = async () => {
    await expect(proof).toBeVisible({ timeout: 15000 });
    await apply.click();
    await expect(panel).toBeHidden();
  };
  await press("Add title card");
  await panel.getByRole("textbox", { name: "Title text" }).fill("New weekend hours");
  await panel.getByRole("spinbutton", { name: "Duration in seconds" }).fill("2");
  await expect(proof).toBeVisible();
  const original = await proof.getAttribute("src");
  expect((await get()).version).toBe(project.version);
  await page.screenshot({ path: info.outputPath("title.png") });
  await commit();
  await expect(preview.getByRole("img")).toHaveAttribute("src", original!);
  await press("Edit title card");
  await panel.getByRole("textbox", { name: "Title text" }).fill("A quieter weekend");
  await commit();
  expect((await track("text"))?.[0]?.text).toBe("A quieter weekend");
  await press("Duplicate layer");
  await panel.getByRole("textbox", { name: "Title text" }).fill("Sundays from noon");
  await commit();
  expect((await track("text"))?.map((c) => c.start_ms)).toEqual([0, 2000]);
  await press("Photo motion");
  const choose = async (name: string, option: string) => {
    await panel.getByRole("combobox", { name }).click();
    await page.getByRole("option", { name: option, exact: true }).click();
  };
  await choose("Camera movement", "Zoom in");
  await panel.getByRole("radio", { name: "End", exact: true }).click();
  await panel.getByRole("slider", { name: "Zoom" }).press("ArrowRight");
  await choose("Entrance", "Slide up");
  await expect(proof).toBeVisible({ timeout: 15000 });
  const beforeLogo = await proof.getAttribute("src");
  await page.screenshot({ path: info.outputPath("motion.png") });
  await commit();
  expect((await track("video"))?.[0]).toMatchObject({
    duration_ms: 5000,
    motion: { to: { zoom: expect.closeTo(1.41, 4) } },
    transition: { kind: "slide_up" },
  });
  await page.setViewportSize({ width: 390, height: 844 });
  await press("Add logo");
  await panel.getByRole("checkbox", { name: "logo.png" }).click();
  await expect(proof).toBeVisible();
  // At 30 fps this falls between frames. The first visible instant
  // of a new logo still needs to have a different picture.
  const withLogo = await proof.getAttribute("src");
  expect(withLogo === beforeLogo).toBe(false);
  await page.screenshot({ path: info.outputPath("logo.png") });
  expect(await panel.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await commit();
  expect(await track("overlay")).toHaveLength(1);
  await expect(preview.getByRole("img")).toHaveAttribute("src", withLogo!);
  await press("Edit logo");
  await expect(proof).toBeVisible();
  await app.call(
    "content.timeline_edit",
    { project_id: id, edits: [{ edit: "trim", clip_id: "c1", duration_ms: 4200 }] },
    ws,
  );
  await expect(panel.getByText(/This draft changed/)).toBeVisible();
  await expect(apply).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  expect((await track("video"))?.[0]?.duration_ms).toBe(4200);
  expect(await app.call("content.renders", { id }, ws)).toEqual([]);
});

import { expect, test } from "./fixtures";
import { picture } from "./pictures";
import type { ContentProject } from "../../src/contracts";

test("play and seek the saved draft, stop after a remote edit and keep exports separate", async ({
  page,
  app,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Moving pictures");
  const a = await picture(app.call, ws, "opening.png", 50);
  const b = await picture(app.call, ws, "closing.png", 170);
  const project = (await app.call(
    "content.video_create",
    {
      title: "Workshop",
      asset_ids: [a, b],
      crossfade_ms: 0,
      seconds_per_picture: 3.5,
    },
    ws,
  )) as ContentProject;
  const id = project.id;
  await app.call(
    "content.captions_import",
    {
      project_id: id,
      burn_in: false,
      text: "1\n00:00:00,000 --> 00:00:03,500\nFirst room\n\n2\n00:00:03,500 --> 00:00:07,000\nSecond room\n",
    },
    ws,
  );
  await app.open(page, "/content/projects/" + id, ws);
  const preview = page.getByRole("region", { name: "Draft preview" });
  const button = (name: string) => preview.getByRole("button", { name });
  const timeline = page.getByRole("region", { name: "Timeline" });
  const scrub = preview.getByRole("slider", { name: "Moment" });
  await expect(preview.getByText(/First room/)).toBeVisible();
  await button("Mute preview").click();
  await button("Play draft").click();
  await expect(button("Pause preview")).toBeVisible({ timeout: 30000 });
  await expect.poll(async () => Number(await scrub.inputValue())).toBeGreaterThan(200);
  await button("Pause preview").click();
  const still = await scrub.inputValue();
  await expect(preview.getByRole("img")).toHaveAttribute("src", /^data:image\/jpeg/);
  await expect(button("Unmute preview")).toBeVisible();
  expect(await scrub.inputValue()).toBe(still);
  await timeline.getByRole("button", { name: /Clip 2,/ }).click();
  await expect(scrub).toHaveValue("3500");
  await expect(preview.getByText(/Second room/)).toBeVisible();
  await button("Play draft").click();
  await expect(button("Pause preview")).toBeVisible();
  await preview.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("playback.png") });
  await expect(button("Replay draft")).toBeVisible({ timeout: 30000 });
  await expect(scrub).toHaveValue("7000");
  await button("Replay draft").click();
  await expect(button("Pause preview")).toBeVisible({ timeout: 30000 });
  await app.call(
    "content.timeline_edit",
    { project_id: id, edits: [{ edit: "trim", clip_id: "c1", duration_ms: 1000 }] },
    ws,
  );
  await expect(button("Play draft")).toBeVisible({ timeout: 15000 });
  await expect(preview.getByRole("img")).toHaveAttribute("src", /^data:image\/png/, { timeout: 20000 });
  await expect(button("Unmute preview")).toBeVisible();
  expect(await app.call("content.renders", { id }, ws)).toEqual([]);
  await page.setViewportSize({ width: 390, height: 844 });
  await preview.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("playback-phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

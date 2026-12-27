import { readFile } from "node:fs/promises";
import AxeBuilder from "@axe-core/playwright";
import type { Brand, ContentProject, CalendarEntry } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { picture } from "./pictures";

test("choose the client's kit and revise one caption and date without rebuilding the plan", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio briefs");
  await app.call("content.brand_save", { kit: { name: "Morning House" } }, ws);
  const b = (await app.call("content.brand_save", { kit: { name: "Studio Lime" } }, ws)) as Brand;
  await app.open(page, "/content?view=projects", ws);
  await page.getByRole("button", { name: "New", exact: true }).click();
  await page.getByRole("menuitem", { name: "Campaign" }).click();
  const dialog = page.getByRole("dialog", { name: "New campaign" });
  await dialog.getByLabel("Name", { exact: true }).fill("Open studio");
  await dialog.getByLabel("What it is for").fill("Book open studio visits");
  await dialog.getByLabel("Who it is for").fill("Visitors");
  const start = dialog.getByRole("button", { name: "Start the campaign" });
  await expect(start).toBeDisabled();
  await dialog.getByRole("combobox", { name: "Brand kit" }).click();
  await page.getByRole("option", { name: "Studio Lime" }).click();
  await start.click();
  await expect(page).toHaveURL(/\/content\/projects\/prj_/);
  const id = new URL(page.url()).pathname.split("/").pop()!;
  const project = async () => (await app.call("content.project_get", { id }, ws)) as ContentProject;
  expect((await project()).brand_id).toBe(b.id);
  await page.getByRole("button", { name: "Draft a plan" }).click();
  const pieces = page.getByRole("region", { name: "Campaign assets" });
  const edit = pieces.getByRole("button", { name: "Caption and date" }).first();
  await expect(edit).toBeVisible({ timeout: 20_000 });
  const before = await project();
  await edit.click();
  const editor = page.getByRole("dialog", { name: "Caption and date" });
  await editor.getByLabel("Post text").fill("Visit on Saturday. Reserve a seat.");
  await editor.getByLabel("Planned date").fill("2027-05-22");
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(pieces).toContainText("Visit on Saturday.");
  const latest = await project();
  const content = (p: ContentProject) => p.body as { pieces: Record<string, unknown>[] };
  expect(content(latest).pieces).toEqual([
    {
      ...content(before).pieces[0],
      post_text: "Visit on Saturday. Reserve a seat.",
      publish_on: "2027-05-22",
    },
    ...content(before).pieces.slice(1),
  ]);
  await edit.click();
  await editor.getByLabel("Post text").fill("Keep my unsaved words");
  await app.call(
    "content.project_save",
    { id, version: latest.version, title: "New studio brief", body: latest.body },
    ws,
  );
  await editor.getByRole("button", { name: "Save" }).click();
  await expect(editor.getByRole("alert")).toBeVisible();
  await expect(editor.getByLabel("Post text")).toHaveValue("Keep my unsaved words");
  expect(content(await project()).pieces).toEqual(content(latest).pieces);
});

test("review original-size proofs, play the clip, approve a version and download only what was approved", async ({
  app,
  page,
}, info) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("Proofs");
  const pic = await picture(app.call, ws, "cover.png", 30);
  const kit = (await app.call(
    "content.brand_save",
    {
      kit: {
        name: "Orchid studio",
        colours: [
          { hex: "#211742", role: "primary" },
          { hex: "#f7edd5", role: "background" },
        ],
      },
    },
    ws,
  )) as Brand;
  const campaign = (await app.call(
    "content.project_save",
    {
      kind: "campaign",
      title: "Open studio weekend",
      brand_id: kit.id,
      body: {
        brief: {
          goal: "Fill weekend classes",
          audience: "First-time visitors",
          channels: ["instagram"],
          asset_ids: [pic],
        },
        storyboard: [{ id: "opening", description: "The first lesson", asset_id: pic, seconds: 1 }],
        pieces: [
          {
            id: "hello",
            title: "Open the doors",
            kind: "image",
            channel: "instagram",
            publish_on: "2027-05-22",
            template: "photo_headline",
            slots: { headline: "Open studio", subline: "Saturday from ten", photo: pic },
            formats: ["instagram_portrait", "instagram_story"],
            post_text: "Drop by this Saturday. First session at ten.",
          },
          {
            id: "film",
            title: "The first lesson",
            kind: "video",
            channel: "instagram",
            publish_on: "2027-05-23",
            shots: ["opening"],
            formats: ["instagram_story"],
            post_text: "A closer look at the studio.",
          },
        ],
      },
    },
    ws,
  )) as ContentProject;
  const id = campaign.id;
  await app.call("content.campaign_produce", { project_id: id }, ws);
  const calendar = async () => (await app.call("content.campaign_calendar", { id }, ws)) as CalendarEntry[];
  await expect
    .poll(
      async () => (await calendar()).flatMap((r) => Object.values(r.proofs).map((p) => p.render?.state)),
      { timeout: 60_000 },
    )
    .toEqual(["done", "done", "done"]);
  await app.open(page, "/content/projects/" + id, ws);
  const pieces = page.getByRole("region", { name: "Campaign assets" });
  const previews = pieces.getByRole("button", { name: /^Preview / });
  await expect(previews).toHaveCount(3);
  await pieces.getByRole("heading", { name: "Open the doors" }).scrollIntoViewIfNeeded();
  await pieces.evaluate((e) => e.scrollIntoView({ block: "start" }));
  await expect(pieces.locator("img").first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("campaign-proofs.png"), animations: "disabled" });
  await previews.first().click();
  const proof = page.getByRole("dialog");
  const approve = proof.getByRole("button", { name: "Approve", exact: true });
  await expect(approve).toBeVisible();
  await expect(proof.locator("img")).toBeVisible();
  await page.screenshot({ path: info.outputPath("campaign-review.png"), animations: "disabled" });
  const checks = await new AxeBuilder({ page }).analyze();
  expect(
    checks.violations
      .filter((v) => v.impact === "critical" || v.impact === "serious")
      .map((v) => [v.id, v.nodes.map((n) => n.target)]),
  ).toEqual([]);
  await approve.click();
  await expect(proof.getByText("Approved", { exact: true })).toBeVisible();
  await proof.getByRole("button", { name: "Next" }).click();
  await expect(proof.getByText("2 of 3")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  const clip = proof.locator("video");
  await expect(clip).toBeVisible({ timeout: 10_000 });
  await expect.poll(async () => clip.evaluate((el: HTMLVideoElement) => el.readyState)).toBeGreaterThan(1);
  await expect(approve).toBeVisible();
  await clip.evaluate(async (el: HTMLVideoElement) => {
    el.muted = true;
    await el.play();
  });
  await expect.poll(async () => clip.evaluate((el: HTMLVideoElement) => el.currentTime)).toBeGreaterThan(0);
  await proof.getByRole("button", { name: "Previous" }).click();
  await expect(proof.getByText("2 of 3")).toBeVisible();
  await page.keyboard.press("Escape");
  const pack = page.getByRole("region", { name: "Campaign ZIP" });
  await expect(pack).toContainText("1 of 3 files ready");
  await pack.getByRole("button", { name: "Create ZIP" }).click();
  const downloaded = page.waitForEvent("download");
  await pack.getByRole("button", { name: "Download ZIP" }).click();
  const bytes = await readFile(await (await downloaded).path());
  expect(bytes.subarray(0, 2).toString()).toBe("PK");
  expect(bytes.toString("latin1")).toContain("calendar.csv");
  expect(bytes.toString("latin1")).toContain("instagram_portrait.");
  expect(bytes.toString("latin1")).not.toContain("instagram_story.");
  await page.setViewportSize({ width: 390, height: 844 });
  await pieces.evaluate((e) => e.scrollIntoView({ block: "start" }));
  await page.screenshot({ path: info.outputPath("campaign-phone.png"), animations: "disabled" });
  expect(await pieces.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await previews.first().click();
  await expect(proof.locator("img")).toBeVisible();
  const project = (await calendar())[0]!.proofs.instagram_portrait!.project_id;
  const old = (await app.call("content.project_get", { id: project }, ws)) as ContentProject;
  await app.call(
    "content.project_save",
    { id: project, title: "Updated headline", version: old.version, body: old.body },
    ws,
  );
  await expect(proof.getByRole("alert")).toContainText("This file changed");
  await expect(approve).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(pack.getByRole("button", { name: "Download ZIP" })).toHaveCount(0);
});

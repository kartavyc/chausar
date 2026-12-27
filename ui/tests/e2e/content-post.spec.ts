import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import AxeBuilder from "@axe-core/playwright";
import type { PostView, Brand, ContentProject, CalendarEntry } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { picture } from "./pictures";

async function setup(app: Stage) {
  const ws = await app.workspace("Switchkar studio");
  const pic = await picture(app.call, ws, "poster.png", 0);
  await app.call(
    "content.brand_save",
    { kit: { name: "Another firm", disclaimers: ["Unrelated disclaimer"] } },
    ws,
  );
  const brand = (await app.call(
    "content.brand_save",
    { kit: { name: "Switchkar", disclaimers: ["No placement guarantee."] } },
    ws,
  )) as Brand;
  const campaign = (await app.call(
    "content.project_save",
    {
      kind: "campaign",
      title: "Portfolio clinic",
      brand_id: brand.id,
      body: {
        brief: {
          goal: "Reach new jobseekers",
          audience: "Career switchers",
          channels: ["linkedin"],
          asset_ids: [pic],
        },
        pieces: [
          {
            id: "intro",
            title: "Portfolio review",
            kind: "image",
            channel: "linkedin",
            publish_on: "2027-05-22",
            template: "photo_headline",
            slots: { headline: "Show your best work", subline: "Book a portfolio review", photo: pic },
            formats: ["linkedin_square"],
            post_text: "Changing careers? Bring a portfolio.",
          },
        ],
      },
    },
    ws,
  )) as ContentProject;
  const id = campaign.id;
  await app.call("content.campaign_produce", { project_id: id }, ws);
  const proof = async () =>
    ((await app.call("content.campaign_calendar", { id }, ws)) as CalendarEntry[])[0]?.proofs
      ?.linkedin_square;
  await expect.poll(async () => (await proof())?.render?.state, { timeout: 45_000 }).toBe("done");
  return { id, ws, proof, brand };
}

test("hand the reviewed LinkedIn image and required lines to a draft, never send and never stage it twice", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90_000);
  const { id, ws } = await setup(app);
  const writes: string[] = [];
  page.on("websocket", (s) =>
    s.on("framesent", (event) => {
      const m = String(event.payload);
      if (m.includes('"op":"social.')) writes.push(m);
    }),
  );
  await app.open(page, "/content/projects/" + id, ws);
  const assets = page.getByRole("region", { name: "Campaign assets" });
  await expect(assets.getByRole("button", { name: "Add to Posts" })).toHaveCount(0);
  await assets.getByRole("button", { name: /^Preview / }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Approve", exact: true }).click();
  await dialog.getByRole("button", { name: "Add to Posts" }).click();
  await expect(dialog.getByRole("img")).toBeVisible();
  await expect(dialog).toContainText("No placement guarantee.");
  await expect(dialog).not.toContainText("Unrelated disclaimer");
  await expect(dialog.getByLabel("Post text")).toHaveValue("Changing careers? Bring a portfolio.");
  await expect(dialog.getByLabel("When to post")).toHaveValue("2027-05-22T10:00");
  const save = dialog.getByRole("button", { name: "Save post draft" });
  await dialog.getByRole("button", { name: "Include required lines" }).click();
  await dialog.getByLabel("Picture description").fill("An invitation to a portfolio review");
  await expect(save).toBeEnabled();
  await page.screenshot({ path: info.outputPath("post.png"), animations: "disabled" });
  const check = await new AxeBuilder({ page }).include('[role="dialog"]').analyze();
  expect(
    check.violations.filter((v) => v.impact === "critical" || v.impact === "serious").map((v) => v.id),
  ).toEqual([]);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("post-phone.png"), animations: "disabled" });
  expect(writes.some((m) => m.includes('"social.schedule"'))).toBe(false);
  await save.click();
  await expect(dialog).toContainText("An invitation to a portfolio review");
  await expect(dialog).toContainText("No placement guarantee.");
  await expect(dialog).toContainText("LinkedIn");
  const posts = async () =>
    ((await app.call("social.month", { month: "2027-05" }, ws)) as { posts: PostView[] }).posts;
  const draft = (await posts())[0]!;
  expect(draft.state).toBe("draft");
  const waiting = page.waitForEvent("download");
  await dialog.getByRole("button", { name: "Download post file" }).click();
  const download = await waiting;
  expect(
    createHash("sha256")
      .update(await readFile(await download.path()))
      .digest("hex"),
  ).toBe(draft.file!.sha256);
  await page.evaluate(() =>
    Object.defineProperty(navigator, "clipboard", {
      value: {
        writeText: async (text: string) => {
          document.body.dataset.copied = text;
        },
      },
    }),
  );
  await dialog.getByRole("button", { name: "Copy the words" }).click();
  expect(await page.evaluate(() => document.body.dataset.copied)).toBe(draft.text);
  expect((await posts())[0]?.state).toBe("draft");
  await page.screenshot({ path: info.outputPath("saved-post.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await assets.getByRole("button", { name: "Add to Posts" }).click();
  await save.click();
  await expect(dialog).toContainText("already in Posts");
  expect(await posts()).toHaveLength(1);
  await dialog.getByRole("link", { name: "Open Posts" }).click();
  await page
    .getByRole("button", { name: /Changing careers/ })
    .first()
    .click({ timeout: 5000 });
  await expect(dialog.getByRole("button", { name: "Download post file" })).toBeEnabled();
  await app.call("files.write", { path: draft.file!.path, text: "This is a different file." }, ws);
  await expect(dialog).toContainText("The original file changed");
  await expect(dialog.getByRole("button", { name: "Download post file" })).toHaveCount(0);
  expect(writes.filter((m) => m.includes('"social.approve"') || m.includes('"social.post_now"'))).toEqual([]);
});

test("a brand edit blocks a stale draft until the approved campaign is reopened", async ({ app, page }) => {
  test.setTimeout(90_000);
  const { id, ws, proof, brand } = await setup(app);
  const item = (await proof())!;
  await app.call(
    "content.review",
    { id: item.project_id, action: "approve", expected_render_id: item.render!.id },
    ws,
  );
  await app.open(page, "/content/projects/" + id, ws);
  await page.getByRole("button", { name: "Add to Posts" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText("No placement guarantee.");
  await app.call(
    "content.brand_save",
    {
      id: brand.id,
      version: brand.version,
      kit: { name: "Switchkar", disclaimers: ["Review the new wording."] },
    },
    ws,
  );
  const save = dialog.getByRole("button", { name: "Save post draft" });
  await expect(dialog).toContainText("This campaign changed.");
  await expect(save).toBeDisabled();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Add to Posts" }).click();
  await expect(dialog).toContainText("Review the new wording.");
});

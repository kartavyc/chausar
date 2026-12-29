import { readFileSync } from "node:fs";
import type { ContentProject, Render } from "../../src/contracts";
import { test, expect } from "./fixtures";
import { picture } from "./pictures";

test("review the opening, fix a price, compare and check the exported video with its actual SRT", async ({
  app,
  page,
}, info) => {
  test.setTimeout(110000);
  const ws = await app.workspace("Tea counter");
  const asset = await picture(app.call, ws, "tea-counter.png", 42);
  const { id } = (await app.call(
    "content.project_save",
    {
      kind: "video",
      title: "Sunday tea",
      body: {
        width: 320,
        height: 480,
        fps: 25,
        tracks: [
          { id: "main", kind: "video", clips: [{ id: "counter", asset_id: asset, duration_ms: 2200 }] },
        ],
        captions: {
          burn_in: false,
          language: "hi-IN",
          cues: [
            { start_ms: 100, end_ms: 950, text: "रविवार की चाय" },
            { start_ms: 1000, end_ms: 2100, text: "₹४९९ & pickup" },
          ],
        },
      },
    },
    ws,
  )) as ContentProject;
  await page.setViewportSize({ width: 1024, height: 800 });
  await app.open(page, "/content/projects/" + id, ws);
  const open = () => page.getByRole("button", { name: "Review cut", exact: true }).press("Enter");
  const modal = page.getByRole("dialog");
  const button = (name: string) => modal.getByRole("button", { name, exact: true });
  await open();
  await expect(modal.getByRole("img")).toBeVisible({ timeout: 15000 });
  await button("Add opening title").press("Enter");
  await modal.getByRole("textbox", { name: "Title text" }).fill("Tea for two");
  await expect(modal.getByRole("img", { name: "Preview before saving" })).toBeVisible({ timeout: 15000 });
  await button("Apply to video").click();
  await expect(modal).toBeHidden();
  await open();
  await button("Check numbers").press("Enter");
  await button("Fix this caption").press("Enter");
  const text = modal.getByRole("textbox", { name: "Caption text" });
  await expect(text).toHaveValue("₹४९९ & pickup");
  await text.fill("₹५४९ & pickup");
  await text.press("Control+Enter");
  await expect(modal).toBeHidden();
  await open();
  await button("Compare with version 2").click();
  await button("Check numbers").press("Enter");
  await expect(modal.getByText("₹४९९ & pickup", { exact: true })).toBeVisible();
  await expect(modal.getByText("₹५४९ & pickup", { exact: true })).toBeVisible();
  await expect(modal.getByRole("img")).toHaveCount(2, { timeout: 20000 });
  await page.screenshot({ path: info.outputPath("compare.png") });
  expect(await app.call("content.renders", { id }, ws)).toEqual([]);
  await button("Export version 3").click();
  await expect(modal.locator("video")).toHaveAttribute("src", /^blob:/, { timeout: 65000 });
  await expect(modal.getByText("The SRT file matches the saved words and times.")).toBeVisible();
  await button("Check numbers").click();
  await expect
    .poll(() => modal.locator("video").evaluate((video: HTMLVideoElement) => video.currentTime))
    .toBeCloseTo(1.55, 2);
  const renders = (await app.call("content.renders", { id }, ws)) as Render[];
  expect(renders).toHaveLength(1);
  expect(renders[0]).toMatchObject({ state: "done", project_version: 3 });
  const download = page.waitForEvent("download");
  await button("Download SRT").click();
  expect(readFileSync(await (await download).path(), "utf8")).toContain("₹५४९ &amp; pickup");
  await page.screenshot({ path: info.outputPath("handoff.png") });
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 360, height: 780 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.reload();
  await page.getByRole("button", { name: "वीडियो जाँचें", exact: true }).press("Enter");
  await button("संस्करण 2 से तुलना करें").press("Enter");
  await button("अंक जाँचें").press("Enter");
  await expect(modal.getByRole("img")).toHaveCount(2, { timeout: 20000 });
  expect(await modal.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("comparison-hi.png") });
});

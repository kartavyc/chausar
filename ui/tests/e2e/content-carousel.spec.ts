import AxeBuilder from "@axe-core/playwright";
import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";

test("a post becomes a recoverable ordered carousel with a caption, descriptions and a reviewed download", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90_000);
  const ws = await app.workspace("Atelier");
  await app.open(page, "/content", ws);
  const post = page.getByRole("textbox", { name: "Headline", exact: true });
  await post.fill("The interview starts here");
  const open = page.getByRole("button", { name: "Carousel", exact: true });
  await open.click();
  const modal = page.getByRole("dialog");
  const button = (name: string) => modal.getByRole("button", { name, exact: true });
  const input = modal.getByRole("textbox", { name: "Slide headline" });
  await expect(input).toHaveValue("The interview starts here");
  await expect(button("Save slides")).toHaveAttribute("aria-disabled", "true");
  await button("Slide 2").click();
  await input.fill("Tell a story");
  await modal.getByRole("textbox", { name: "Line under it" }).fill("Start with the problem you solved");
  await modal.getByRole("textbox", { name: "Image description" }).fill("वृत्त और तीर");
  await button("Duplicate slide").click();
  await input.fill("Make the outcome clear");
  await button("Move slide left").click();
  await button("Slide 3").click();
  await expect(input).toHaveValue("Tell a story");
  await button("Remove slide").click();
  await button("Undo slide change").click();
  await expect(input).toHaveValue("Tell a story");
  await modal.getByRole("textbox", { name: "Shared caption" }).fill("Three ways to prepare");
  await button("Keep draft").click();
  await expect(post).toHaveValue("The interview starts here");
  expect(await app.call("content.projects", {}, ws)).toEqual([]);
  await page.reload();
  await open.click();
  await expect(input).toHaveValue("Tell a story");
  await expect(modal.locator("img")).toHaveCount(4);
  await page.screenshot({ path: info.outputPath("carousel.png") });
  const checks = await new AxeBuilder({ page }).analyze();
  expect(
    checks.violations
      .filter((v) => v.impact === "critical" || v.impact === "serious")
      .map((v) => [v.id, v.nodes.map((n) => n.target)]),
  ).toEqual([]);
  await page.setViewportSize({ width: 375, height: 812 });
  await button("Slide 1").click();
  await expect(input).toHaveValue("The interview starts here");
  await expect(modal.locator("img")).toHaveCount(4);
  await expect(modal.getByText("Updating preview")).toHaveCount(0);
  expect(await modal.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("carousel-small.png") });
  await button("Save slides").click();
  await page.setViewportSize({ width: 1200, height: 850 });
  await expect(page.getByText("Three ways to prepare", { exact: true })).toBeVisible();
  const previews = page.getByRole("button", { name: /^Preview / });
  await expect(previews).toHaveCount(3, { timeout: 20_000 });
  await page.getByRole("button", { name: "Edit order and caption" }).click();
  await button("Move slide 2 down").click();
  await modal.getByRole("textbox", { name: "Shared caption" }).fill("Try these before your interview");
  await button("Save").click();
  await expect(page.getByText("Try these before your interview", { exact: true })).toBeVisible();
  const pack = page.getByRole("button", { name: "Create ZIP" });
  await expect(pack).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "Review slides" }).click();
  await expect(modal.getByRole("heading", { name: "Slide 1" })).toBeVisible();
  for (let index = 0; index < 3; index++) {
    await button("Approve").click();
    await expect(modal.getByText("Approved", { exact: true })).toBeVisible();
    if (index !== 2) await button("Next").click();
  }
  await page.keyboard.press("Escape");
  await pack.click();
  const download = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download ZIP" }).click();
  const data = await readFile(await (await download).path());
  for (const name of ["01.jpg", "02.jpg", "03.jpg", "caption.txt", "alt-text.txt"])
    expect(data.includes(Buffer.from(name))).toBe(true);
  await page.screenshot({ path: info.outputPath("carousel-pack.png") });

  // Changing one child must preserve the other two approvals, but invalidate the old download.
  await previews.first().click();
  await button("Open editor").click();
  const back = page.getByRole("button", { name: "Back to carousel" });
  await expect(back).toBeVisible();
  await expect(page.getByRole("button", { name: "Approve", exact: true })).toHaveCount(0);
  await page.getByRole("textbox", { name: "Headline", exact: true }).fill("The interview starts tomorrow");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(back).toBeVisible();
  await back.click();
  await page.getByRole("button", { name: "Refresh this slide" }).click();
  await expect(previews).toHaveCount(3, { timeout: 20_000 });
  await expect(page.getByText("2 of 3 files ready for the ZIP")).toBeVisible();
  await expect(pack).toHaveAttribute("aria-disabled", "true");
  await page.getByRole("button", { name: "Review slides" }).click();
  await button("Approve").click();
  await expect(modal.getByText("Approved", { exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByText("3 of 3 files ready for the ZIP")).toBeVisible();

  // Even when the version did not change, replacing a proof requires a new review.
  await page.getByRole("button", { name: "Refresh files", exact: true }).click();
  const warning = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(warning.getByText(/New images use the latest designs/)).toBeVisible();
  await warning.getByRole("button", { name: "Replace files" }).click();
  await expect(page.getByText("0 of 3 files ready for the ZIP")).toBeVisible();
  await expect(previews).toHaveCount(3, { timeout: 20_000 });
  await expect(pack).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByRole("button", { name: "Download ZIP" })).toHaveCount(0);
  await page.getByRole("button", { name: "Review slides" }).click();
  await expect(button("Approve")).toBeVisible();
  await page.keyboard.press("Escape");
  await app.open(page, "/content", ws);
  await expect(post).toHaveValue("The interview starts here");
  await open.click();
  await expect(button("Slide 3")).toHaveCount(0);
});

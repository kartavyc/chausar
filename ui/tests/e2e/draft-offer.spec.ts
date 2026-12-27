import { expect, test } from "./fixtures";
test("search offers a question without overwriting a new-chat draft or putting the question in the address", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Search drafts");
  await app.open(page, "/chat/new", ws);
  const text = page.locator("textarea").first();
  await text.fill("Keep my original notes");
  const search = page.getByRole("dialog").getByRole("combobox");
  await expect(async () => {
    await page.keyboard.press("ControlOrMeta+k");
    await expect(search).toBeVisible({ timeout: 1000 });
  }).toPass();
  await search.fill("Compare two packaging options");
  await page.getByText("Ask Chausar: Compare two packaging options", { exact: true }).click();
  await expect(text).toHaveValue("Keep my original notes");
  await expect(page.getByText("Your current draft is unchanged.")).toBeVisible();
  expect(page.url()).not.toContain("packaging");
  await expect(search).toBeHidden();
  await page.screenshot({ animations: "disabled", path: info.outputPath("offer.png") });
  await page.getByRole("button", { name: "Add to your draft" }).click();
  await expect(text).toHaveValue("Keep my original notes\n\nCompare two packaging options");
  await page.reload();
  await expect(text).toHaveValue("Keep my original notes\n\nCompare two packaging options");
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});
test("a link is an offer, never an instruction, and Home starters leave a draft intact", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Old links");
  await app.open(page, "/chat/new?text=Review%20this%20file", ws);
  const box = page.locator("textarea").first();
  await expect(page.getByText("Review this question", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("");
  await page.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(box).toHaveValue("");
  expect(page.url()).not.toContain("Review");
  await app.open(page, "/", ws);
  await box.fill("Keep this private");
  await page.getByText("Find out how I could earn more", { exact: true }).click();
  await expect(page.getByText("Your current draft is unchanged.")).toBeVisible();
  await expect(box).toHaveValue("Keep this private");
  await page.getByRole("button", { name: "Dismiss", exact: true }).click();
  await expect(box).toHaveValue("Keep this private");
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

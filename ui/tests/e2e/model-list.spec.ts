import { test, expect, KEYS } from "./fixtures";

test("model pins and hidden choices survive reload and stay with one workspace without changing its AI", async ({
  fresh,
  page,
}, info) => {
  fresh.ai.models = ["small-test-1", "gpt-5-fixture", "studio-large", "studio-short"];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const one = await fresh.workspace("Studio one");
  const two = await fresh.workspace("Studio two");
  const saved = () => fresh.call("providers.choices", {}, one);
  const before = await saved();
  await fresh.open(page, "/settings/ai", one);
  const edit = page.getByRole("button", { name: "Organise models for OpenAI", exact: true });
  await edit.click();
  const manager = page.getByRole("dialog", { name: "Models for OpenAI", exact: true });
  const filter = manager.getByRole("searchbox");
  await filter.fill("STUDIO");
  const hide = manager.getByRole("button", { name: "Hide studio-short", exact: true });
  await expect(hide).toBeEnabled();
  await hide.click();
  await manager.getByRole("button", { name: "Pin studio-large", exact: true }).click();
  await expect(manager.getByText("Hidden", { exact: true })).toBeVisible();
  await expect(manager.getByText("Pinned", { exact: true })).toBeVisible();
  await filter.clear();
  await page.screenshot({ path: info.outputPath("models.png"), animations: "disabled" });
  await manager.getByRole("button", { name: "Done", exact: true }).click();
  await page.reload();
  const models = page.getByRole("combobox", { name: "Model", exact: true }).first();
  await models.click();
  const options = page.getByRole("option");
  await expect(options.nth(1)).toHaveText("studio-large");
  await expect(page.getByRole("option", { name: "studio-short" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  expect(await saved()).toEqual(before);
  const other = await page.context().newPage();
  await fresh.open(other, "/settings/ai", two);
  await other.getByRole("combobox", { name: "Model", exact: true }).first().click();
  await expect(other.getByRole("option", { name: "studio-short" })).toBeVisible();
  await other.close();
  await page.setViewportSize({ width: 390, height: 820 });
  await edit.click();
  await expect(manager.getByRole("button", { name: "Show studio-short", exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("models-narrow.png"), animations: "disabled" });
  await manager.getByRole("button", { name: "Reset model list" }).click();
  await expect(hide).toBeVisible();
  await manager.getByRole("button", { name: "Done", exact: true }).click();
  await models.click();
  await expect(page.getByRole("option", { name: "studio-short" })).toBeVisible();
  expect(await saved()).toEqual(before);
});

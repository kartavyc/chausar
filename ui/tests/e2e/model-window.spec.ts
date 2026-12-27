/**
 * The model window, with the keys alone. The stand-in AI lists two models and refuses the first, as
 * OpenAI does for a model an account may not use, so Chausar asks the owner to choose another.
 */
import type { Page } from "@playwright/test";
import { KEYS, expect, test } from "./fixtures";

type P = { id: string; state: string; fix?: { kind: string } | null; answered_at: number | null };
const SHOTS = process.env.SHOTS;

/** Tab until `name` has the focus, as someone without a mouse would. */
async function reach(page: Page, name: string) {
  const target = page.getByRole("button", { name, exact: true }).first();
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press("Tab");
    if (await target.evaluate((el) => el === document.activeElement)) return;
  }
  throw new Error(`Not reachable with Tab: ${name}`);
}

test("a model is chosen in the model window with the keys alone", async ({ page, fresh }) => {
  fresh.ai.models = ["small-test-1", "small-test-2"];
  fresh.ai.refused = ["small-test-1"];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good }).catch(() => null);
  const openai = async () =>
    ((await fresh.call("providers.list")) as P[]).find((x) => x.id === "openai") as P;
  expect((await openai()).fix?.kind).toBe("choose_model");

  await fresh.open(page, "/settings/ai");
  const choose = page.getByRole("button", { name: "Choose a model OpenAI" });
  await expect(choose).toBeVisible();

  // Opened and closed again without choosing.
  await reach(page, "Choose a model OpenAI");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Choose a model" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(choose).toBeFocused();

  // Opened, a model chosen from the list, and used.
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  const model = dialog.getByRole("combobox", { name: "Model" });
  for (let i = 0; i < 5 && !(await model.evaluate((el) => el === document.activeElement)); i++)
    await page.keyboard.press("Tab");
  await expect(model).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("option", { name: "small-test-2" })).toBeVisible();
  // Just after the list opens, while it slides into place, a press of the arrow can be lost (the
  // focus is put back on the first choice); on a busy computer that takes longer. As with the
  // shortcuts, it is pressed again until the second choice has the focus, which also holds when
  // it already has it (the last choice does not move on).
  await expect(async () => {
    await page.keyboard.press("ArrowDown");
    await expect(page.getByRole("option", { name: "small-test-2" })).toBeFocused({ timeout: 1000 });
  }).toPass();
  await page.keyboard.press("Enter");
  await expect(model).toHaveText("small-test-2");
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/9-model-chosen.png` });
  await reach(page, "Use it");
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();

  await expect.poll(async () => (await openai()).state).toBe("ready");
  expect((await openai()).fix ?? null).toBeNull();
  await expect(choose).toHaveCount(0);
});

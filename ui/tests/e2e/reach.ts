import { expect, type Locator, type Page } from "@playwright/test";

/** Walk with real Tab presses. A missing or ambiguous target should report its own error,
 * not masquerade as a control that keyboard users cannot reach. */
export async function reach(page: Page, target: Locator) {
  await expect(target).toBeVisible();
  for (let i = 0; i < 120; i++) {
    await page.keyboard.press("Tab");
    if (await target.evaluate((el) => el === document.activeElement)) return;
  }
  throw new Error(`Not reachable with Tab: ${target.toString()}`);
}

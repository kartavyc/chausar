/**
 * Every screen with a fixed address opens on an empty workspace, and every command of the search palette does
 * something: no empty window, no screen that broke, no address with nothing at it, no error in the console.
 * The places are read from the areas' own lists, so a new screen is walked without anybody adding it here.
 */
import { execFileSync } from "node:child_process";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const script = new URL("../../../scripts/screens.mjs", import.meta.url).pathname;
const places = JSON.parse(execFileSync("node", [script, "--list"], { encoding: "utf8" })) as {
  screens: string[];
  commands: string[];
};

/** What went wrong in the page itself since the last look. */
function listen(page: Page) {
  let heard: string[] = [];
  page.on("pageerror", (e) => heard.push(e.message));
  page.on("console", (m) => {
    if (m.type() === "error") heard.push(m.text());
  });
  return () => {
    const said = heard;
    heard = [];
    return said;
  };
}
const main = (page: Page) => page.locator("main").first();

test("every screen opens on an empty workspace", async ({ page, app }) => {
  test.setTimeout(240_000);
  const workspace = await app.workspace("Every screen");
  const errors = listen(page);
  await app.open(page, "/", workspace);
  const wrong: string[] = [];
  for (const at of places.screens.filter((p) => !p.includes(":") && !p.includes("*"))) {
    const opened = await page.goto(app.url + at).then(
      (r) => (r?.ok() ? "" : `the engine answers ${r?.status()}`),
      (e: Error) => e.message.split("\n")[0] ?? "",
    );
    if (opened) {
      wrong.push(`${at}: ${opened}`);
      continue;
    }
    await expect(main(page)).toBeVisible();
    await page.waitForLoadState("networkidle");
    const text = (await main(page).innerText()).trim();
    if (text.length < 10) wrong.push(`${at}: an empty screen`);
    if (/There is nothing at this address|could not open|went wrong|stopped working/.test(text))
      wrong.push(`${at}: ${text.slice(0, 120)}`);
    for (const e of errors()) wrong.push(`${at}: ${e.slice(0, 200)}`);
  }
  expect(wrong).toEqual([]);
});

test("every command of the palette does something", async ({ page, app }) => {
  test.setTimeout(240_000);
  const workspace = await app.workspace("Every command");
  const errors = listen(page);
  await app.open(page, "/", workspace);
  const wrong: string[] = [];
  for (const name of places.commands) {
    await page.goto(`${app.url}/activity`);
    await expect(main(page)).toBeVisible();
    await page.waitForLoadState("networkidle");
    const look = () =>
      page.evaluate(
        () =>
          `${location.pathname}${location.search}|${document.querySelectorAll("[role=dialog],[role=alertdialog]").length}`,
      );
    const before = await look();
    await page.keyboard.press("ControlOrMeta+k");
    const palette = page.getByRole("dialog");
    await expect(palette).toBeVisible();
    await page.keyboard.type(name);
    const entry = palette.getByRole("option", { name }).first();
    if (
      !(await entry.isVisible({ timeout: 3000 }).catch(() => false)) &&
      !(await entry.waitFor({ timeout: 3000 }).then(
        () => true,
        () => false,
      ))
    ) {
      wrong.push(`${name}: not in the palette`);
      continue;
    }
    await entry.click();
    if (name === "Stop everything agents are doing") {
      // An empty workspace has no work to confirm. Closing the palette alone is not success.
      await expect(page.getByText("Nothing is running", { exact: true })).toBeVisible();
      await expect(palette).toHaveCount(0);
      for (const e of errors()) wrong.push(`${name}: ${e.slice(0, 200)}`);
      continue;
    }
    const changed = await expect
      .poll(look, { timeout: 5000 })
      .not.toBe(before)
      .then(
        () => true,
        () => false,
      );
    if (!changed) wrong.push(`${name}: nothing happened`);
    await page.waitForTimeout(300);
    for (const e of errors()) wrong.push(`${name}: ${e.slice(0, 200)}`);
  }
  expect(wrong).toEqual([]);
});

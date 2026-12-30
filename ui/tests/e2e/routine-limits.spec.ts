import type { Routine } from "../../src/contracts";
import { expect, test } from "./fixtures";

for (const hi of [false, true]) {
  test(`account limits and missed times stay independent after restart (${hi ? "Hindi" : "English"})`, async ({
    app,
    page,
  }, info) => {
    const ws = await app.workspace("Nursery");
    const original = (await app.call(
      "routines.save",
      {
        title: "Plant count",
        schedule: { every: "1h" },
        catch_up: "skip",
        do: { prompt: "Count the seedlings." },
      },
      ws,
    )) as Routine;
    const path = "/routines?open=" + original.id;
    const read = () => app.call("routines.get", { id: original.id }, ws);
    if (hi) {
      await page.setViewportSize({ width: 390, height: 844 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    }
    const change = page.getByRole("button", { name: hi ? "बदलें" : "Change", exact: true });
    const editor = page.getByRole("dialog", { name: hi ? "नियमित काम बदलें" : "Change the routine" });
    const limit = editor.getByRole("combobox", {
      name: hi ? "अगर खाते के इस्तेमाल की सीमा पूरी हो जाए" : "If the account reaches its usage limit",
    });
    const wait = hi ? "खाता फिर उपलब्ध होने तक रुकें" : "Wait until the account is ready";
    const skip = hi ? "इस बार छोड़ दें" : "Skip this run";
    const save = editor.getByRole("button", { name: hi ? "सहेजें" : "Save", exact: true });
    await app.open(page, path, ws);
    await change.click();
    await expect(limit).toHaveText(wait);
    await limit.click();
    await page.getByRole("option", { name: skip }).click();
    await expect(limit).toHaveText(skip);
    await limit.scrollIntoViewIfNeeded();
    await expect
      .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
      .toBeLessThanOrEqual(page.viewportSize()!.width);
    await page.screenshot({
      path: info.outputPath(hi ? "limits-hi.png" : "limits-en.png"),
      animations: "disabled",
    });
    await save.click();
    await expect(editor).toBeHidden();
    const timing = { state: "active", next_at: original.next_at, catch_up: "skip" };
    expect(await read()).toMatchObject({ ...timing, limit_policy: "skip" });
    await page.goto("about:blank");
    await app.kill();
    await app.restart();
    await app.open(page, path, ws);
    await change.click();
    await expect(limit).toHaveText(skip);
    await expect(limit).toHaveAccessibleDescription(
      hi ? "अगली बार का तय समय वही रहेगा।" : "The next scheduled time stays the same.",
    );
    await limit.click();
    await page.getByRole("option", { name: wait }).click();
    await save.click();
    await expect(editor).toBeHidden();
    expect(await read()).toMatchObject({ ...timing, hash: original.hash });
  });
}

test("a new repeating routine can skip a limit and still catch up after downtime", async ({ app, page }) => {
  const ws = await app.workspace("Greenhouse");
  await app.open(page, "/routines", ws);
  await page
    .getByRole("heading", { name: "Routines", level: 1 })
    .locator("..")
    .getByRole("button", { name: "New routine", exact: true })
    .click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  await editor.getByLabel("What to do").fill("Count the new seedlings.");
  const limit = editor.getByRole("combobox", { name: "If the account reaches its usage limit" });
  await expect(limit).toHaveText("Wait until the account is ready");
  const when = editor.getByRole("combobox", { name: "When", exact: true });
  await when.click();
  await page.getByRole("option", { name: "Once", exact: true }).click();
  await expect(limit).toHaveCount(0);
  await when.click();
  await page.getByRole("option", { name: "Every day", exact: true }).click();
  await limit.click();
  await page.getByRole("option", { name: "Skip this run" }).click();
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(editor).toBeHidden();
  expect(await app.call("routines.list", {}, ws)).toMatchObject([
    { state: "active", catch_up: "once", limit_policy: "skip" },
  ]);
});

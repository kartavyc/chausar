/**
 * Asking something on the side, with the keyboard only: the menu is reached with Tab, the side chat
 * opens beside the conversation with the box to write in ready, the answer comes, and Escape closes
 * it and gives focus back. English at 1440 in light, Hindi at 390 in dark.
 */
import AxeBuilder from "@axe-core/playwright";
import { reach } from "./reach";
import { expect, test } from "./fixtures";

const sizes = [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const;

for (const s of sizes)
  test(`a side chat opens, answers and closes with the keyboard (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    const ws = await app.workspace(`Side ${s.language}`);
    const c = (await app.call("conversations.create", {}, ws)) as { id: string };
    await app.call("messages.send", { conversation_id: c.id, text: "Hello" }, ws);
    // Establish the locale before each document starts. The previous page can
    // still be saving its own preferences during a navigation.
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await app.open(page, "/chat/" + c.id, ws);
    await expect(page.getByRole("article").nth(1)).toBeVisible();

    const more = page.getByRole("button", { name: hi ? "इस बातचीत के लिए और" : "More for this conversation" });
    await expect(more).toBeVisible();
    await page.locator("body").focus();
    await reach(page, more);
    await page.keyboard.press("Enter");
    const item = page.getByRole("menuitem", { name: hi ? "साथ में कुछ और पूछें" : "Ask something on the side" });
    await expect(item).toBeVisible();
    // Radix changes focus on the next task. Wait for each key to land.
    const choices = page.getByRole("menuitem");
    await page.keyboard.press("Home");
    for (let i = 0; i < (await choices.count()); i++) {
      await expect(choices.nth(i)).toBeFocused();
      if (await item.evaluate((el) => el === document.activeElement)) break;
      await page.keyboard.press("ArrowDown");
    }
    await expect(item).toBeFocused();
    await page.keyboard.press("Enter");

    const close = page.getByRole("button", { name: hi ? /पैनल बंद/ : "Close panel" });
    await expect(close).toBeVisible();
    const box = page.getByRole("textbox", { name: /Message|संदेश/ }).last();
    // On a phone the keyboard does not pop up by itself: the box is one Tab away.
    if (hi) await reach(page, box);
    await expect(box).toBeFocused();
    await page.keyboard.type("What did I ask?");
    // On a phone Enter is a new line; Ctrl+Enter sends everywhere.
    await page.keyboard.press(hi ? "Control+Enter" : "Enter");
    await expect(page.getByRole("article").filter({ hasText: "What did I ask?" })).toBeVisible();
    await expect(page.getByRole("article")).toHaveCount(4);
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/side-chat-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
      )
      .toEqual([]);

    await page.keyboard.press("Escape");
    await expect(close).toBeHidden();
    // Focus is back in the conversation, not lost.
    await expect(page.locator("body")).not.toBeFocused();
    expect(await page.evaluate(() => document.activeElement?.closest("main") !== null)).toBe(true);
  });

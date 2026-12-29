import type { Conversation } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const language of ["en", "hi"]) {
  test(`an out-of-credit owner can check the matching account without losing a draft in ${language}`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Rang prints");
    const chat = (await app.call(
      "conversations.create",
      { title: "Invitation pricing" },
      ws,
    )) as Conversation;
    if (language === "hi") {
      await page.setViewportSize({ width: 420, height: 760 });
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
      );
    }
    await app.open(page, "/chat/" + chat.id, ws);
    const editor = page.locator("#main [data-chat-main] textarea[data-message]");
    const draft = "Please keep delivery separate";
    await expect(editor).toBeVisible();
    app.ai.outOfCredit = true;
    await editor.fill("Check the invitation quote");
    await page.getByRole("button", { name: language === "hi" ? "भेजें" : "Send", exact: true }).click();
    await expect(editor).toHaveValue("");
    await editor.fill(draft);
    const name = language === "hi" ? "AI प्लान देखें" : "Review AI plan";
    const button = page.getByRole("button", { name, exact: true });
    await expect(button).toBeVisible();
    const before = app.ai.seen.length;
    await button.click();
    const dialog = page.getByRole("dialog", { name });
    await expect(dialog).toContainText("OpenAI");
    await expect(dialog).not.toContainText(KEYS.good);
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(editor).toHaveValue(draft);
    expect(app.ai.seen).toHaveLength(before);
  });
}

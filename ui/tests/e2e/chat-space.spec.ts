import { test, expect } from "./fixtures";
import type { Conversation } from "../../src/contracts";

test("a reply leaves room to read while the audience, model, receipt and follow-up remain reachable", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio South");
  const chat = (await app.call("conversations.create", { title: "Open house" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: "Help us describe the studio" }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const buttons = [
    /Who can read this chat\?$/,
    /AI for this chat$/,
    /^Last reply · /,
    /^Suggest a follow-up$/,
  ].map((name) => page.getByRole("button", { name }));
  const [audience, model, receipt] = buttons;
  await expect(audience!).toContainText("Studio South");
  await expect(model!).toContainText("small-test-1");
  const check = async (width: number, height: number, limit: number) => {
    await page.setViewportSize({ width, height });
    for (const button of buttons) await expect(button).toBeVisible();
    await page.evaluate(async () => {
      await document.fonts.ready;
    });
    const rows = [];
    for (const button of buttons) {
      const box = (await button.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(width);
      rows.push(box.y + box.height / 2);
    }
    await page.screenshot({ path: info.outputPath("composer-" + width + ".png") });
    expect(Math.max(...rows) - Math.min(...rows)).toBeLessThan(limit);
  };
  await check(1280, 720, 6);
  await check(390, 844, 45);
  await receipt!.click();
  await expect(page.getByRole("heading", { name: "How this was made" })).toBeVisible();
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(page.getByRole("textbox", { name: /Message Chausar/ })).toHaveValue("");
});

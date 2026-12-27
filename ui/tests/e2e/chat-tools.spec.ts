import { expect, test } from "./fixtures";

test("tools share the file picker with keyboard commands, preserve the draft and leave room for Send", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const chat = (await app.call("conversations.create", { title: "Handout" }, ws)) as { id: string };
  await app.open(page, "/chat/" + chat.id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" }).first();
  const tools = page.getByRole("button", { name: "Tools", exact: true });
  const send = page.getByRole("button", { name: "Send", exact: true });
  const voice = page.getByRole("button", { name: "Voice mode", exact: true });
  const menu = page.getByRole("menu", { name: "Tools" });
  const draft = "Polish the client handout";
  await box.fill(draft);
  await expect(tools).toBeVisible();
  for (const width of [1280, 390]) {
    await page.setViewportSize({ width, height: 760 });
    await page.evaluate(async () => {
      await document.fonts.ready;
    });
    await expect
      .poll(async () => {
        const bounds = await Promise.all([tools, voice, send].map((el) => el.boundingBox()));
        const centers = bounds.map((b) => b!.y + b!.height / 2);
        return Math.max(...centers) - Math.min(...centers);
      })
      .toBeLessThan(6);
    await tools.press("Enter");
    await expect(menu.getByRole("menuitem", { name: "Browse workspace" })).toBeFocused();
    await expect(menu.getByRole("menuitem", { name: "Connect an app" })).toBeVisible();
    await expect(menu.getByRole("menuitem", { name: "Meeting notes" })).toBeVisible();
    await page.screenshot({ path: info.outputPath("tools-" + width + ".png") });
    await page.keyboard.press("Escape");
    await expect(tools).toBeFocused();
    await tools.press("Enter");
    await menu.getByRole("menuitem", { name: "Browse workspace" }).press("Enter");
    await expect(page.getByRole("dialog", { name: "Browse workspace" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(box).toBeFocused();
    await expect(box).toHaveValue(draft);
  }
});

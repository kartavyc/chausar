import { test, expect } from "./fixtures";
import { desktopComputers } from "./computers";
import type { Conversation } from "../../src/contracts";

test("on Mac a business owner can review a reply without losing the draft or the order details", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Ira Paper Co.");
  const chat = (await app.call(
    "conversations.create",
    { title: "Wedding stationery quote" },
    ws,
  )) as Conversation;
  const request =
    "Meera needs 120 invitations at ₹85 each and 30 thank-you cards at ₹40. What should I quote?";
  app.ai.turns.push({
    when: request,
    steps: [
      () => ({
        text: "**Quote Meera ₹11,400** for the stationery. Delivery is extra.\n\n|Item|Quantity|Amount|\n|---|---:|---:|\n|Invitations|120|₹10,200|\n|Thank-you cards|30|₹1,200|\n\nWould you like me to draft a reply with the delivery date?",
      }),
    ],
  });
  await desktopComputers(page, app, ws, []);
  await page.addInitScript(() => Object.defineProperty(navigator, "platform", { value: "MacIntel" }));
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.emulateMedia({ colorScheme: "light", reducedMotion: "reduce" });
  await page.goto("http://tauri.localhost/chat/" + chat.id);
  const editor = page.locator("textarea[data-message]");
  await editor.fill(request);
  await editor.press("Enter");
  const answer = page.getByRole("article", { name: "Chausar said" });
  await expect(answer.getByRole("cell", { name: "₹10,200" })).toBeVisible();
  const details = page.getByRole("button", { name: /^Last reply · / });
  await expect(details).toBeVisible();
  await expect(page.getByRole("button", { name: "Conversations", exact: true })).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await expect(page.getByRole("button", { name: "Close panel" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /All computers/ })).toHaveCount(0);
  await page.mouse.move(1, 1);
  await page.evaluate(() => document.fonts.ready.then(() => undefined));
  await page.screenshot({ path: info.outputPath("owner-mac-light.png") });
  const draft = "Include Friday delivery and keep it as a draft.";
  await editor.fill(draft);
  const tools = page.getByRole("button", { name: "Chat tools", exact: true });
  const pins = page.getByRole("button", { name: "Pinned messages" });
  await expect(pins).toBeHidden();
  await tools.press("Enter");
  await expect(pins).toHaveText("Pinned messages");
  await expect(page.getByRole("button", { name: "Add a side tab" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("owner-mac-tools.png") });
  await pins.click();
  await expect(page.getByRole("dialog", { name: "Pinned messages" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(pins).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(tools).toBeFocused();
  await expect(pins).toBeHidden();
  await expect(editor).toHaveValue(draft);
  await details.click();
  await expect(page.getByRole("region", { name: "Selected reply" })).toContainText("₹11,400");
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(editor).toHaveValue(draft);
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.setViewportSize({ width: 960, height: 680 });
  await expect(answer.getByRole("cell", { name: "₹1,200" })).toBeInViewport();
  await expect(editor).toBeInViewport();
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(960);
  await page.screenshot({ path: info.outputPath("owner-mac-dark.png") });
});

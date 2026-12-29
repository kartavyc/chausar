import { test, expect } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";

test("a reply leaves room to read while the audience, model, receipt and follow-up remain reachable", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio South");
  const chat = (await app.call("conversations.create", { title: "Open house" }, ws)) as Conversation;
  await app.call("messages.send", { conversation_id: chat.id, text: "Help us describe the studio" }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  const receipt = page.getByRole("button", { name: /^Last reply · / });
  const title = page.getByRole("heading", { level: 1, name: chat.title });
  const log = page.getByRole("log", { name: "Conversation" });
  const editor = page.getByRole("textbox", { name: /Message Chausar/ });
  const audience = page.getByRole("button", { name: /Who can read this chat\?$/ });
  const model = page.getByRole("button", { name: /AI for this chat$/ });
  const follow = page.getByRole("button", { name: /^Suggest a follow-up$/ });
  await expect(audience).toHaveAccessibleName(/Studio South/);
  await expect(model).toHaveAccessibleName(/small-test-1/);
  await expect(history).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("textbox", { name: "Search conversations" })).toBeHidden();
  await expect(page.getByRole("button", { name: "Close panel" })).toBeHidden();
  const check = async (width: number, height: number) => {
    await page.setViewportSize({ width, height });
    for (const element of [title, receipt, log, editor, audience, model, follow])
      await expect(element).toBeVisible();
    await page.evaluate(async () => {
      await document.fonts.ready;
    });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
    expect((await title.boundingBox())!.width).toBeGreaterThan(80);
    const button = (await receipt.boundingBox())!;
    const transcript = (await log.boundingBox())!;
    expect(button.y + button.height).toBeLessThanOrEqual(transcript.y + 1);
    expect(transcript.height).toBeGreaterThan(height * 0.42);
    expect(transcript.y + transcript.height).toBeLessThanOrEqual((await editor.boundingBox())!.y + 1);
    await page.screenshot({ path: info.outputPath("composer-" + width + ".png") });
  };
  await check(1280, 720);
  await history.click();
  await expect(history).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByRole("textbox", { name: "Search conversations" })).toBeFocused();
  await receipt.click();
  const selected = page.getByRole("region", { name: "Selected reply" });
  await expect(selected.getByRole("link", { name: "Open reply" })).toBeVisible();
  await expect(history).toHaveAttribute("aria-expanded", "false");
  await page.getByRole("button", { name: "Close panel" }).click();
  await check(390, 844);
  const tools = page.getByRole("button", { name: "Chat tools", exact: true });
  await tools.press("Enter");
  await expect(page.getByRole("button", { name: "Add a side tab", exact: true })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(tools).toBeFocused();
  await expect(tools).toHaveAttribute("aria-expanded", "false");
  await editor.fill("Unsent draft");
  await receipt.click();
  await expect(selected).toContainText("Here is a short answer.");
  await page.getByRole("button", { name: "Close panel" }).click();
  await expect(editor).toHaveValue("Unsent draft");
});

test("the inspector stays with the chosen reply across reloads and new turns", async ({ app, page }) => {
  const ws = await app.workspace("Selected replies");
  const chat = (await app.call("conversations.create", { title: "Workshop prices" }, ws)) as Conversation;
  const ask = async (when: string, text: string) => {
    app.ai.turns.push({ when, steps: [() => ({ text })] });
    await app.call("messages.send", { conversation_id: chat.id, text: when }, ws);
    const answer = async () =>
      ((await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[]).find(
        (m) =>
          m.state === "complete" &&
          m.sender.kind === "agent" &&
          m.parts.some((p) => p.type === "text" && p.text === text),
      );
    await expect.poll(answer).toBeTruthy();
    return (await answer())!;
  };
  const chosen = await ask("Price for beginners?", "Start with **eight seats**.");
  await ask("Price for advanced?", "Allow **five seats**.");
  await app.open(page, "/chat/" + chat.id, ws);
  const row = page.getByRole("article").filter({ hasText: "eight seats" });
  await row.hover();
  await row.getByRole("button", { name: "More for this message" }).click();
  await page.getByRole("menuitem", { name: "How this was made" }).click();
  const selection = page.getByRole("region", { name: "Selected reply" });
  const verify = async () => {
    await expect(selection.locator("strong")).toHaveText("eight seats");
    await expect(selection).not.toContainText("**");
    await expect(selection.getByRole("link", { name: "Open reply" })).toHaveAttribute(
      "href",
      "/chat/" + chat.id + "?message=" + chosen.id,
    );
    expect(new URL(page.url()).searchParams.get("panel")).toBe("run:" + chosen.run_id + ":" + chosen.id);
  };
  await verify();
  await page.reload();
  await verify();
  await ask("And on Sundays?", "Try **ten seats**.");
  await expect(page.getByRole("log").getByText("ten seats")).toBeVisible();
  await verify();
});

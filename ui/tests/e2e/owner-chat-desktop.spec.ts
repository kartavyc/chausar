import { test, expect } from "./fixtures";
import { research, turns, words } from "./earning";
import { testPort } from "./loopback";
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
  const editor = page.locator("#main [data-chat-main] textarea[data-message]");
  await editor.fill(request);
  await editor.press("Enter");
  const answer = page.getByRole("article", { name: "Chausar said" });
  await expect(answer.getByRole("cell", { name: "₹10,200" })).toBeVisible();
  const more = page.getByRole("button", { name: "More for this conversation" });
  const details = page.getByRole("menuitem", { name: /^Last reply · / });
  await expect(page.getByRole("button", { name: "Find in this conversation" })).toBeVisible();
  await expect(
    page.getByRole("button", {
      name: /^(Last reply · |Chat tools$|Add a side tab$|Files and results$|Plan$)/,
    }),
  ).toHaveCount(0);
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
  const tools = page.getByRole("menuitem", { name: "Chat tools", exact: true });
  const pins = page.getByRole("button", { name: "Pinned messages" });
  await expect(pins).toBeHidden();
  await more.press("Enter");
  await expect(details).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Add a side tab" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: "Files and results" })).toBeVisible();
  await tools.press("Enter");
  await expect(pins).toHaveText("Pinned messages");
  await expect(page.getByRole("button", { name: "Team and tasks" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("owner-mac-tools.png") });
  await pins.click();
  await expect(page.getByRole("dialog", { name: "Pinned messages" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(pins).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
  await expect(pins).toBeHidden();
  await expect(editor).toHaveValue(draft);
  await more.click();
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

test("desktop starts with the draft and keeps it while browsing history at phone width", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Cedar Studio");
  await app.call("conversations.create", { title: "Packaging ideas" }, ws);
  await app.call("agents.create", { name: "Packaging desk" }, ws);
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.goto("http://tauri.localhost/chat");
  const editor = page.locator("#main [data-chat-main] textarea[data-message]");
  await expect(editor).toBeFocused();
  await expect(page.getByRole("textbox", { name: "Search conversations" })).toHaveCount(0);
  await page.getByRole("button", { name: "More ideas" }).click();
  await page.getByRole("menuitem", { name: "Plan this week" }).click();
  await expect(editor).toHaveValue(/Review my open tasks/);
  await editor.fill("Keep my prices private");
  const recipients = page.getByRole("button", { name: /^Choose who answers/ });
  const specialist = page.getByRole("menuitemcheckbox", { name: "Packaging desk" });
  await recipients.click();
  await specialist.click();
  await expect(recipients).toContainText("Packaging desk");
  await expect(editor).toHaveValue("");
  await editor.fill("A separate question");
  await recipients.click();
  await expect(specialist).toHaveAttribute("aria-checked", "true");
  await specialist.click();
  await expect(editor).toHaveValue("Keep my prices private");
  await page.setViewportSize({ width: 390, height: 800 });
  const history = page.getByRole("button", { name: "Conversations", exact: true });
  await history.click();
  const sheet = page.getByRole("dialog", { name: "Conversations" });
  await expect(sheet.getByRole("link", { name: "Packaging ideas" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(history).toBeFocused();
  await expect(editor).toHaveValue("Keep my prices private");
  await history.click();
  await sheet.getByRole("link", { name: "Packaging ideas" }).click();
  await expect(editor).toHaveValue("");
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "New conversation", exact: true }).click();
  await expect(editor).toHaveValue("Keep my prices private");
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("only choosing the work opens it beside desktop chat and the saved plan stays in reach", async ({
  app,
  page,
}, info) => {
  test.setTimeout(120_000);
  const ws = await app.workspace("June Staffing");
  const pages = await research(testPort(70 + info.workerIndex));
  const before = app.ai.turns;
  app.ai.turns = [...before, ...turns("en", pages.url)];
  try {
    await desktopComputers(page, app, ws, []);
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.goto("http://tauri.localhost/chat");
    const editor = page.locator("#main [data-chat-main] textarea[data-message]");
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const ask = async (text: string, reply: string) => {
      await editor.fill(text);
      await editor.press("Enter");
      await expect(page.getByRole("article").getByText(reply).last()).toBeVisible({ timeout: 45000 });
      await expect(button("Close panel")).toHaveCount(0);
    };
    await ask(words.en.wants, words.en.asks);
    await ask(words.en.answers, words.en.found);
    await expect(button("Ways to earn")).toBeVisible();
    await expect(button("What we know about you")).toHaveCount(0);
    await button("More for this conversation").click();
    await page.getByRole("menuitem", { name: "What we know about you" }).click();
    await expect(page.getByRole("heading", { name: "What we know about you" })).toBeVisible();
    await button("Close panel").click();
    await button("Ways to earn").click();
    await button("Look at " + words.en.ways[0]).click();
    await button("Choose this one").click();
    await button("Make a plan of it").click();
    await expect(page.getByRole("heading", { name: "The problem", exact: true })).toBeVisible();
    const work = button("Plan");
    await expect(work).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("Ready to switch on").last()).toBeVisible({ timeout: 30000 });
    const saved = new URL(page.url()).searchParams.get("panel");
    expect(saved).toMatch(/^plan:.+/);
    await editor.fill("Keep Friday free");
    await work.click();
    await expect(button("Close panel")).toHaveCount(0);
    await expect(editor).toHaveValue("Keep Friday free");
    await work.press("Enter");
    await expect(page.getByRole("heading", { name: "The problem", exact: true })).toBeVisible();
    expect(new URL(page.url()).searchParams.get("panel")).toBe(saved);
    await expect(editor).toHaveValue("Keep Friday free");
    await expect(editor).toBeInViewport();
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.fonts.ready);
    await page.screenshot({ path: info.outputPath("owner-plan.png") });
  } finally {
    app.ai.turns = before;
    await pages.stop();
  }
});

test("an immediate Escape closes only the newly opened pinned list", async ({ app, page }) => {
  const ws = await app.workspace("Kitchen orders");
  const chat = (await app.call("conversations.create", { title: "Friday orders" }, ws)) as Conversation;
  await desktopComputers(page, app, ws, []);
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto("http://tauri.localhost/chat/" + chat.id);
  const more = page.getByRole("button", { name: "More for this conversation" });
  await more.click();
  await page.getByRole("menuitem", { name: "Chat tools", exact: true }).click();
  const pins = page.getByRole("button", { name: "Pinned messages" });
  await expect(pins).toBeVisible();
  // Press Escape in the first frame. The inner focus trap can be visible
  // before its key listener replaces the outer one.
  await page.evaluate(() => {
    const changes = new MutationObserver(() => {
      const top = document.querySelectorAll('[role="dialog"][data-state="open"]');
      if (top.length !== 2) return;
      changes.disconnect();
      top[1]!.querySelector("button")!.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Escape",
          bubbles: true,
          cancelable: true,
        }),
      );
    });
    changes.observe(document.body, { childList: true, subtree: true });
  });
  await pins.click();
  await expect(page.getByRole("dialog", { name: "Pinned messages" })).toHaveCount(0);
  await expect(pins).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(more).toBeFocused();
});

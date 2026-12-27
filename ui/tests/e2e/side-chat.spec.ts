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
  test(`a temporary question opens, answers and closes with the keyboard (${s.language} ${s.width})`, async ({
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

    app.ai.asked = [];
    app.ai.turns = [
      { when: "What did I ask?", steps: [() => ({ text: "You said hello." })] },
      { when: "Which word?", steps: [() => ({ text: "Hello." })] },
      { when: "New session?", steps: [() => ({ text: "Starting fresh." })] },
    ];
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
    const box = page.getByRole("textbox", { name: hi ? "अलग सवाल" : "Side question" });
    const surface = hi
      ? page.getByRole("dialog", { name: "साथ में कुछ और पूछें" })
      : page.getByRole("complementary", { name: "Details" });
    await expect(surface.getByText(hi ? /कंपनी इन्हें रख सकती है/ : /AI provider may keep/)).toBeVisible();
    // On a phone the keyboard does not pop up by itself: the box is one Tab away.
    if (hi) await reach(page, box);
    await expect(box).toBeFocused();
    await page.keyboard.type("What did I ask?");
    // On a phone Enter is a new line; Ctrl+Enter sends everywhere.
    await page.keyboard.press(hi ? "Control+Enter" : "Enter");
    await expect(page.getByRole("article").filter({ hasText: "What did I ask?" })).toBeVisible();
    await expect(surface.getByRole("article").last()).toHaveText("You said hello.");
    await box.fill("Which word?");
    await box.press("Control+Enter");
    await expect(surface.getByRole("article")).toHaveCount(4);
    await expect(surface.getByRole("article").last()).toHaveText("Hello.");
    const followUp = JSON.stringify(app.ai.asked.at(-1)?.input);
    expect(followUp).toContain("What did I ask?");
    expect(followUp).toContain("You said hello.");
    expect(followUp).toContain("Which word?");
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
    await expect(more).toBeFocused();
    await more.click();
    await item.click();
    await expect(surface.getByRole("article")).toHaveCount(0);
    await expect(box).toHaveValue("");
    await box.fill("New session?");
    await box.press("Control+Enter");
    await expect(surface.getByRole("article").last()).toHaveText("Starting fresh.");
    const next = JSON.stringify(app.ai.asked.at(-1)?.input);
    expect(next).not.toContain("You said hello.");
    expect(next).not.toContain("Which word?");
    await page.reload();
    await expect(more).toBeVisible();
    await expect(surface).toHaveCount(0);
    await expect(page.getByRole("article")).toHaveCount(2);
    expect(await app.call("conversations.list", {}, ws)).toHaveLength(1);
    expect(await app.call("messages.queue", { conversation_id: c.id }, ws)).toEqual([]);
  });

test("a temporary question in a group waits for the chosen agent and preserves the main draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Paper Mill");
  const first = (await app.call("agents.create", { name: "Amita" }, ws)) as { id: string };
  const second = (await app.call("agents.create", { name: "Lalita" }, ws)) as { id: string };
  const chat = (await app.call(
    "conversations.create",
    { agent_ids: [first.id, second.id], kind: "group", title: "Supplies" },
    ws,
  )) as { id: string };
  app.ai.asked = [];
  const question = "Who is answering me?";
  app.ai.turns = [{ when: question, steps: [() => ({ text: "I am Lalita." })] }];
  await app.open(page, "/chat/" + chat.id, ws);
  const main = page.locator("textarea[data-message]").first();
  await main.fill("Ask about ink on Friday");
  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Ask something on the side" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  const box = panel.getByRole("textbox");
  await box.fill(question);
  await box.press("Enter");
  await expect(panel.getByRole("button", { name: "Ask", exact: true })).toBeDisabled();
  const requests = () => app.ai.asked?.filter((body) => JSON.stringify(body.input).includes(question));
  expect(requests()).toHaveLength(0);
  const choice = panel.getByRole("combobox", { name: "Choose an agent" });
  await choice.click();
  await page.getByRole("option", { name: "Lalita" }).click();
  await box.press("Enter");
  await expect(panel.getByRole("article", { name: "Lalita said" })).toHaveText("I am Lalita.");
  await expect(choice).toBeDisabled();
  expect(requests()).toHaveLength(1);
  expect(JSON.stringify(requests()?.[0]?.input)).toContain("Lalita");
  expect(JSON.stringify(requests()?.[0]?.input)).not.toContain("Ask about ink on Friday");
  await page.keyboard.press("Escape");
  await expect(main).toHaveValue("Ask about ink on Friday");
  expect(await app.call("messages.list", { conversation_id: chat.id }, ws)).toEqual([]);
  expect(await app.call("messages.queue", { conversation_id: chat.id }, ws)).toEqual([]);
});

test("/btw cannot accidentally start a saved conversation without an existing chat", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Books and paper");
  await app.open(page, "/chat/new", ws);
  const main = page.locator("textarea[data-message]").first();
  await main.fill("/btw Private draft in a new chat");
  await main.press("Enter");
  await expect(page.getByText("You cannot open a side conversation here.")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
    "Private draft in a new chat",
  );
  await page.reload();
  await expect(main).toHaveValue("");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

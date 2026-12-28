import type { Conversation, MessageSent } from "../../src/contracts";
import type { SavedMessageSide } from "../../src/features/chat/message-side";
import { expect, KEYS, test } from "./fixtures";

test("opens two private side chats from their own messages after reload and clears them with the main chat", async ({
  fresh: app,
  page,
}) => {
  await page.setViewportSize({ width: 1320, height: 920 });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Ink workshop");
  const main = (await app.call("conversations.create", { title: "Ink order" }, ws)) as Conversation;
  const first = "Review the blue ink order";
  const second = "Review the grey ink order";
  app.ai.turns = [
    { when: first, steps: [() => ({ text: "Blue order reviewed." })] },
    { when: second, steps: [() => ({ text: "Grey order reviewed." })] },
    { when: "Can we use the smaller tin?", steps: [() => ({ text: "Use a 20 mL tin." })] },
    { when: "Which carton fits?", steps: [() => ({ text: "Use a 40 cm carton." })] },
  ];
  const seed = async (text: string) => {
    const sent = (await app.call("messages.send", { conversation_id: main.id, text }, ws)) as MessageSent;
    await expect
      .poll(async () => ((await app.call("runs.get", { id: sent.run_id }, ws)) as { state: string }).state)
      .toBe("done");
    return sent.message_id;
  };
  const firstId = await seed(first);
  const secondId = await seed(second);
  const parent = "/chat/" + main.id;
  await app.open(page, parent, ws);
  const row = (text: string) => page.getByRole("article", { name: "You said" }).filter({ hasText: text });
  const sidePanel = page.getByRole("complementary", { name: "Details" });
  const start = async (source: string, title: string, question: string, answer: string) => {
    await row(source).getByRole("button", { name: "More for this message" }).click();
    await page.getByRole("menuitem", { name: "Start a private side chat" }).click();
    const dialog = page.getByRole("dialog", { name: "Start a private side chat" });
    await expect(dialog).toContainText("Every device connected as the owner can see this side chat.");
    await expect(dialog).toContainText("Its AI can use the text of this message.");
    await expect(dialog).toContainText(
      "Clearing the main chat or erasing this message removes the side chat.",
    );
    await dialog.getByRole("textbox", { name: "Name" }).fill(title);
    await dialog.getByRole("button", { name: "Open side chat" }).click();
    await expect(sidePanel.getByText("Private side chat · Text messages only")).toBeVisible();
    await sidePanel.locator("textarea[data-message]").fill(question);
    await sidePanel.getByRole("button", { name: "Send", exact: true }).click();
    await expect(sidePanel.getByText(answer, { exact: true })).toBeVisible();
    await sidePanel.getByRole("button", { name: "Close panel" }).click();
  };
  await start(first, "Tin size", "Can we use the smaller tin?", "Use a 20 mL tin.");
  await start(second, "Carton size", "Which carton fits?", "Use a 40 cm carton.");
  const getSides = () =>
    app.call("conversations.message_sides", { id: main.id }, ws) as Promise<SavedMessageSide[]>;
  const sides = await getSides();
  expect(sides).toHaveLength(2);
  expect(sides).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ title: "Tin size", message_id: firstId }),
      expect.objectContaining({ title: "Carton size", message_id: secondId }),
    ]),
  );

  await page.reload();
  const tin = row(first).getByRole("button", { name: "Open Tin size · Private side chat" });
  const carton = row(second).getByRole("button", { name: "Open Carton size · Private side chat" });
  await expect(row(second).getByRole("button", { name: "Open Tin size · Private side chat" })).toHaveCount(0);
  await expect(row(first).getByRole("button", { name: "Open Carton size · Private side chat" })).toHaveCount(
    0,
  );
  await tin.press("Enter");
  await expect(sidePanel.getByText("Use a 20 mL tin.")).toBeVisible();
  await expect(sidePanel.getByText("Use a 40 cm carton.")).toHaveCount(0);
  await expect(sidePanel.getByRole("link", { name: "Go to the original message" })).toHaveAttribute(
    "href",
    parent + "?message=" + firstId,
  );
  await sidePanel.getByRole("button", { name: "Close panel" }).click();
  await carton.click();
  await expect(sidePanel.getByText("Use a 40 cm carton.")).toBeVisible();
  await expect(sidePanel.getByText("Use a 20 mL tin.")).toHaveCount(0);
  const mainHistory = await app.call("messages.list", { conversation_id: main.id }, ws);
  expect(JSON.stringify(mainHistory)).not.toMatch(/smaller tin|carton fits|20 mL tin|40 cm carton/);
  await sidePanel.getByRole("button", { name: "Close panel" }).click();

  await page.getByRole("button", { name: "More for this conversation" }).click();
  await page.getByRole("menuitem", { name: "Clear conversation", exact: true }).click();
  const clear = page.getByRole("dialog", { name: "Clear this conversation?" });
  await expect(clear).toContainText("any private side chats started from them");
  await clear.getByRole("button", { name: "Clear conversation" }).click();
  await expect(tin).toHaveCount(0);
  await expect(carton).toHaveCount(0);
  await expect.poll(getSides).toEqual([]);
  for (const side of sides) {
    await expect(app.call("conversations.get", { id: side.id }, ws)).rejects.toThrow();
  }
  await page.reload();
  await expect(page.getByRole("button", { name: /Open .*Private side chat/ })).toHaveCount(0);
});

test("a narrow Hindi chat reopens the private branch from the source message", async ({
  fresh: app,
  page,
}) => {
  await page.setViewportSize({ width: 420, height: 840 });
  await app.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await app.workspace("Paper workshop");
  const main = (await app.call("conversations.create", { title: "Paper order" }, ws)) as Conversation;
  const source = "Check the paper size";
  await app.call("messages.send", { conversation_id: main.id, text: source }, ws);
  await page.addInitScript(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await app.open(page, "/chat/" + main.id, ws);
  const message = page.locator("article").filter({ hasText: source }).first();
  await message.getByRole("button", { name: "इस संदेश के लिए और" }).click();
  await page.getByRole("menuitem", { name: "निजी अलग चैट शुरू करें" }).click();
  const dialog = page.getByRole("dialog", { name: "निजी अलग चैट शुरू करें" });
  await expect(dialog).toContainText("मालिक के तौर पर जुड़ा हर डिवाइस यह अलग चैट देख सकता है।");
  await dialog.getByRole("textbox", { name: "नाम" }).fill("काग़ज़ का माप");
  await dialog.getByRole("button", { name: "अलग चैट खोलें" }).click();
  await expect(page.getByText("निजी अलग चैट · सिर्फ़ टेक्स्ट संदेश")).toBeVisible();
  await page.goto(app.url + "/chat/" + main.id);
  await message.getByRole("button", { name: "काग़ज़ का माप खोलें · निजी अलग चैट" }).click();
  await expect(page.getByRole("link", { name: "मूल संदेश पर जाएँ" })).toBeVisible();
});

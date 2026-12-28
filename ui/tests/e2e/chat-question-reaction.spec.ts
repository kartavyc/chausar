import type { Conversation, Message, MessageSent } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

for (const hindi of [false, true]) {
  test(`reviewing a reaction only answers the current question after confirmation (${hindi ? "hi" : "en"})`, async ({
    fresh: app,
    page,
  }) => {
    await page.setViewportSize({ width: hindi ? 390 : 1280, height: 890 });
    if (hindi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Packing station");
    const chat = (await app.call("conversations.create", { title: "Carton check" }, ws)) as Conversation;
    const prompt = "Check the carton size";
    const question = "Is a 40 cm carton enough?";
    app.ai.turns = [
      {
        when: prompt,
        steps: [
          () => ({ tool: { name: "messages.ask", input: { question, person_only: true } } }),
          () => ({ text: "Size recorded." }),
        ],
      },
    ];
    const sent = (await app.call(
      "messages.send",
      { conversation_id: chat.id, text: prompt },
      ws,
    )) as MessageSent;
    const answer = async () => {
      const messages = (await app.call("messages.list", { conversation_id: chat.id }, ws)) as Message[];
      return messages
        .filter((m) => m.run_id === sent.run_id)
        .flatMap((m) => m.parts)
        .flatMap((part) => (part.type === "question" && part.text === question ? [part.answer ?? null] : []));
    };
    await expect.poll(answer).toEqual([null]);
    await app.open(page, "/chat/" + chat.id, ws);
    const reactions = page.getByRole("group", { name: hindi ? "इमोजी से जवाब दें" : "Answer with a reaction" });
    const review = page.getByRole("dialog", { name: hindi ? "जवाब की समीक्षा करें" : "Review answer" });
    await reactions.getByRole("button", { name: hindi ? "हाँ" : "Yes", exact: true }).click();
    await expect(review).toContainText(question);
    await review.getByRole("button", { name: hindi ? "रद्द करें" : "Cancel", exact: true }).click();
    await expect(review).toHaveCount(0);
    expect(await answer()).toEqual([null]);
    const no = hindi ? "नहीं" : "No";
    await reactions.getByRole("button", { name: no, exact: true }).click();
    await expect(review).toContainText(no);
    await review.getByRole("button", { name: hindi ? /जवाब|उत्तर/ : /^Answer$/ }).click();
    await expect.poll(answer).toEqual([no]);
    await page.reload();
    await expect(page.getByText(question, { exact: true }).first()).toBeVisible();
    await expect(reactions).toHaveCount(0);
    expect(await answer()).toEqual([no]);
  });
}

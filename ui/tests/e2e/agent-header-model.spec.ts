import type { Agent, Conversation, Run } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("the Hindi agent header changes the model and thinking level after the running turn", async ({
  fresh,
  page,
}) => {
  const original = "gpt-5-fixture-original";
  const next = "gpt-5-fixture-next";
  fresh.ai.models = [original, next];
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const ws = await fresh.workspace("Paper studio");
  const a = (await fresh.call("agents.lead", {}, ws)) as Agent;
  await fresh.call("agents.update", { id: a.id, provider_id: "openai", model: original, effort: "low" }, ws);
  const chat = (await fresh.call("conversations.create", { agent_ids: [a.id] }, ws)) as Conversation;
  const input = (text: string) => ({ conversation_id: chat.id, text, mode: "queue" });
  let release = () => {};
  const hold = new Promise<void>((resolve) => {
    release = resolve;
  });
  fresh.ai.asked = [];
  fresh.ai.turns.push({
    when: "First paper request",
    steps: [
      async () => {
        await hold;
        return { text: "The first reply is complete." };
      },
    ],
  });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  try {
    await fresh.open(page, "/chat/" + chat.id, ws);
    const started = (await fresh.call("messages.send", input("First paper request"), ws)) as {
      run_id: string;
    };
    await expect.poll(() => fresh.ai.asked?.length).toBe(1);
    await fresh.call("messages.send", input("Second paper request"), ws);
    await page.getByRole("button", { name: /एजेंट का मॉडल · .*original/ }).click();
    const dialog = page.getByRole("dialog", { name: "एजेंट का मॉडल" });
    await expect(dialog).toContainText("चल रहे जवाब में मॉडल और सोच का स्तर वही रहेगा।");
    await dialog.getByRole("combobox", { name: "मॉडल", exact: true }).click();
    await page.getByRole("option", { name: next, exact: true }).click();
    await dialog.getByRole("combobox", { name: "कितना सोचे" }).click();
    await page.getByRole("option", { name: "ज़्यादा", exact: true }).click();
    await dialog.getByRole("button", { name: "एजेंट का मॉडल सहेजें" }).click();
    await expect(dialog).toHaveCount(0);
    await expect(page.getByRole("button", { name: /चल रहा जवाब पूरा होने के बाद · .*next/ })).toBeVisible();
    const running = (await fresh.call("runs.get", { id: started.run_id }, ws)) as Run;
    expect(running).toMatchObject({ state: "working", choice: { model: original, effort: "low" } });
    expect(fresh.ai.asked).toHaveLength(1);
    release();
    await expect
      .poll(() => fresh.ai.asked)
      .toMatchObject([
        { model: original, reasoning: { effort: "low" } },
        { model: next, reasoning: { effort: "high" } },
      ]);
    const saved = (await fresh.call("conversations.get", { id: chat.id }, ws)) as Conversation;
    expect(saved.choice ?? null).toBeNull();
  } finally {
    release();
  }
});

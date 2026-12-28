import type { Agent, Conversation, MessageSent } from "../../src/contracts";
import { expect, test } from "./fixtures";

const wording = {
  en: { one: "1 team request queued", two: "2 team requests queued", unread: "1 unread" },
  hi: { one: "टीम का 1 अनुरोध कतार में है", two: "टीम के 2 अनुरोध कतार में हैं", unread: "1 बिना पढ़े" },
} as const;

for (const language of ["en", "hi"] as const) {
  test(`Agents updates the team queue separately from unread messages (${language})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Sample print workshop");
    const createAgent = async (name: string) => (await app.call("agents.create", { name }, ws)) as Agent;
    const lead = await createAgent("Nira");
    const helper = await createAgent("Arun");
    const createChat = async (kind: "direct" | "group", agent_ids: string[]) =>
      (await app.call("conversations.create", { kind, agent_ids }, ws)) as Conversation;
    const direct = await createChat("direct", [helper.id]);
    const team = await createChat("group", [lead.id, helper.id]);
    const send = async (chat: Conversation, text: string, to: string[]) =>
      (await app.call(
        "messages.send",
        { conversation_id: chat.id, text, to, mode: "queue" },
        ws,
      )) as MessageSent;
    const state = async (sent: MessageSent, expected: string) => {
      await expect
        .poll(() => app.call("runs.get", { id: sent.run_id }, ws))
        .toMatchObject({ state: expected });
    };
    const activeText = "Review the current print ticket";
    app.ai.turns.push({
      when: activeText,
      steps: [
        (_, signal) =>
          new Promise((resolve) => {
            signal.addEventListener("abort", () => resolve({ text: "Fixture stopped." }), { once: true });
          }),
      ],
    });
    await state(await send(direct, "Review the paper sample", [helper.id]), "done");
    const active = await send(team, activeText, [lead.id]);
    await state(active, "working");

    await page.addInitScript(
      (lang) => localStorage.setItem("chausar.prefs", JSON.stringify({ language: lang })),
      language,
    );
    await app.open(page, "/agents", ws);
    const row = page.getByRole("main").getByRole("listitem").filter({ hasText: "Arun" });
    const words = wording[language];
    await expect(row.getByText(words.unread, { exact: true })).toBeVisible();
    const first = await send(team, "Check the blue proof", [helper.id]);
    expect(first.delivery).toBe("queued");
    await expect(row.getByText(words.one, { exact: true })).toBeVisible();
    const second = await send(team, "Check the green proof", [helper.id]);
    expect(second.delivery).toBe("queued");
    await expect(row.getByText(words.two, { exact: true })).toBeVisible();
    await app.call("messages.queue_cancel", { id: second.message_id }, ws);
    await expect(row.getByText(words.one, { exact: true })).toBeVisible();
    await app.call("runs.stop", { id: active.run_id }, ws);
    await expect(row.getByText(words.one, { exact: true })).toHaveCount(0);
    await expect(row.getByText(words.unread, { exact: true })).toBeVisible();
  });
}

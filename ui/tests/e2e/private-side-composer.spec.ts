import type { Conversation, Message, MessageSent } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

const words = {
  en: {
    send: "Send",
    stop: "Stop",
    delivery: "When to deliver it",
    link: "Open Proof detail · Private side chat",
    waiting: "Wait for the current reply before sending. You can keep writing here.",
  },
  hi: {
    send: "भेजें",
    stop: "रोकें",
    delivery: "कब पहुँचाएँ",
    link: "Proof detail खोलें · निजी अलग चैट",
    waiting: "भेजने से पहले मौजूदा जवाब का इंतज़ार करें। आप यहाँ लिखना जारी रख सकते हैं।",
  },
};

for (const language of ["en", "hi"] as const) {
  test(`${language}: a reopened branch keeps an editable draft while its original agent replies`, async ({
    fresh: app,
    page,
  }) => {
    await page.setViewportSize({ width: 1320, height: 920 });
    await app.call("providers.connect", { id: "openai", key: KEYS.good });
    const ws = await app.workspace("Print workshop");
    const parent = (await app.call("conversations.create", { title: "Print proof" }, ws)) as Conversation;
    const source = (await app.call(
      "messages.send",
      { conversation_id: parent.id, text: "Review the proof" },
      ws,
    )) as MessageSent;
    await expect
      .poll(async () => ((await app.call("runs.get", { id: source.run_id }, ws)) as { state: string }).state)
      .toBe("done");
    const anchor = (await app.call("messages.get", { id: source.message_id }, ws)) as Message;
    const side = (await app.call(
      "conversations.open_message_side",
      {
        id: parent.id,
        message_id: anchor.id,
        expected_updated_at: anchor.updated_at,
        agent_id: parent.agent_ids[0],
        title: "Proof detail",
      },
      ws,
    )) as { id: string };
    const other = (await app.call("agents.create", { name: "Second reviewer" }, ws)) as { id: string };
    await app.call("conversations.update", { id: parent.id, agent_ids: [...parent.agent_ids, other.id] }, ws);

    const draft = "Check the trim size next";
    const first = "Check the paper grain";
    const firstReply = "The paper grain is correct.";
    const nextReply = "Use a 10 cm trim.";
    const release = Promise.withResolvers<void>();
    app.ai.turns = [
      {
        when: first,
        steps: [
          async () => {
            await release.promise;
            return { text: firstReply };
          },
        ],
      },
      { when: draft, steps: [() => ({ text: nextReply })] },
    ];
    await page.addInitScript((language) => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language, enterSends: true }));
    }, language);
    const sends: string[] = [];
    page.on("websocket", (socket) =>
      socket.on("framesent", ({ payload }) => {
        const frame = JSON.parse(String(payload));
        if (frame.op === "messages.send" && frame.input?.conversation_id === side.id)
          sends.push(frame.input.text);
      }),
    );
    await app.open(page, `/chat/${parent.id}`, ws);
    const w = words[language];
    await page.getByRole("button", { name: w.link }).click();
    const panel = page.getByRole("complementary").filter({ has: page.locator("textarea[data-message]") });
    const box = panel.locator("textarea[data-message]");
    const send = panel.getByRole("button", { name: w.send, exact: true });
    const stop = panel.getByRole("button", { name: w.stop, exact: true });
    const status = panel.getByRole("status").filter({ hasText: w.waiting });
    try {
      await box.fill(first);
      await send.click();
      await expect(status).toBeVisible();
      await expect(box).toHaveAccessibleDescription(w.waiting);
      await expect(stop).toBeEnabled();
      await box.fill(draft);
      await expect(send).toBeDisabled();
      await expect(panel.getByRole("button", { name: w.delivery })).toHaveCount(0);
      await send.dispatchEvent("click");
      await box.press("Enter");
      await box.press("ControlOrMeta+Enter");
      await expect(box).toHaveValue(draft);
      await box.press("Shift+Enter");
      await expect(box).toHaveValue(draft + "\n");
      expect(sends).toEqual([first]);
      await expect(
        app.call("messages.send", { conversation_id: side.id, text: "A competing send" }, ws),
      ).rejects.toThrow(/Wait for the current reply/);

      if (language === "hi") {
        await box.press("ControlOrMeta+.");
        await expect(status).toHaveCount(0);
      } else {
        release.resolve();
        await expect(panel.getByText(firstReply)).toBeVisible();
      }
      await expect(send).toBeEnabled();
      await expect(box).toHaveValue(draft + "\n");
      expect(sends).toEqual([first]);
      await box.press("ControlOrMeta+Enter");
      await expect(panel.getByText(nextReply)).toBeVisible();
      expect(sends).toEqual([first, draft]);
      const chat = (await app.call("conversations.get", { id: side.id }, ws)) as Conversation;
      expect(chat.agent_ids).toEqual(parent.agent_ids);
      const main = await app.call("messages.list", { conversation_id: parent.id }, ws);
      expect(JSON.stringify(main)).not.toContain(draft);
    } finally {
      release.resolve();
    }
  });
}

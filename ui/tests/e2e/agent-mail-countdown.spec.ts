import type { Agent, AgentMailCard, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";

test("allow one recipient, stop the first email in chat and deliver the next exactly once", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const box = await standInMail();
  try {
    const ws = await app.workspace("Proof desk");
    const op = (name: string, input: object) => app.call(name, input, ws);
    const from = "desk@studio.test";
    const to = "review@studio.test";
    const { connection_id } = (await op("connections.start", {
      connector: "mail",
      config: { plain: true, poll_seconds: 5 },
      values: box.values(from),
    })) as { connection_id: string };
    const { id } = (await op("agents.create", {
      name: "Typesetter",
      autonomy: "prepare",
      tools: ["inbox.send"],
    })) as Agent;
    const chat = (await op("conversations.create", { kind: "direct", agent_ids: [id] })) as Conversation;
    await op("permissions.save", {
      agent_email: true,
      policy: {
        title: "Print proof",
        rule: "allow",
        scope: {
          tools: ["inbox.send"],
          effects: ["send"],
          agent_ids: [id],
          recipients: [to],
          connectors: ["mail"],
        },
      },
    });
    await app.open(page, "/chat/" + chat.id, ws);
    const send = async (edition: string) => {
      const when = "Send the " + edition + " proof.";
      const input = {
        channel: "mail",
        from: { connection_id },
        to,
        subject: edition + " proof",
        text: "Review the " + edition + " copy.",
        key: "stage-" + edition,
      };
      app.ai.turns.push({
        when,
        steps: [
          () => ({ tool: { name: "inbox.send", input } }),
          () => ({ text: "Check delivery on the card." }),
        ],
      });
      const { run_id } = (await op("messages.send", { conversation_id: chat.id, text: when })) as {
        run_id: string;
      };
      const card = page
        .locator("section")
        .filter({ has: page.getByText("Agent email", { exact: true }) })
        .filter({ hasText: input.text })
        .last();
      await expect(card.getByRole("timer")).toBeVisible();
      await expect(card).toContainText(to);
      await expect(card).toContainText(from);
      await expect(card).toContainText(input.subject);
      const cards = () => op("inbox.agent_mail", { id: run_id }) as Promise<AgentMailCard[]>;
      await expect.poll(cards).toMatchObject([{ state: "queued", recipient: to }]);
      return { card, cards };
    };
    const first = await send("first");
    await first.card.getByRole("button", { name: "Don’t send" }).click();
    await expect(first.card.getByText("Email stopped", { exact: true })).toBeVisible();
    await expect.poll(first.cards).toMatchObject([{ state: "discarded", scheduled_for: null }]);
    const last = await send("final");
    expect(box.sent).toHaveLength(0);
    await expect.poll(last.cards, { timeout: 20_000 }).toMatchObject([{ state: "sent" }]);
    await expect(last.card.getByText("Sent", { exact: true })).toBeVisible();
    expect(box.sent).toHaveLength(1);
    expect(box.sent[0]!.to).toEqual([to]);
    expect(box.sent[0]!.data).toMatch(/^Auto-Submitted: auto-generated/im);
    await page.reload();
    await expect(first.card.getByText("Email stopped", { exact: true })).toBeVisible();
    await expect(last.card.getByText("Sent", { exact: true })).toBeVisible();
    expect(box.sent).toHaveLength(1);
  } finally {
    await box.stop();
  }
});

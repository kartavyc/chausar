import type { Agent, Approval, Conversation, InboxLibrary, ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

for (const language of ["en", "hi"] as const) {
  test(`review only the agent's selected mailbox wording and reject a stale copy (${language})`, async ({
    app,
    page,
  }) => {
    const hi = language === "hi";
    const ws = await app.workspace("Fictional order desk");
    const account = "desk@studio.test";
    const box = await organizationMailbox(account);
    const call = (op: string, input: object) => app.call(op, input, ws);
    try {
      const connection_id = await box.connect(app, ws);
      box.receive("Collection time");
      const { thread } = await filedEmail(app, ws, connection_id, "Collection time");
      const view = (await call("inbox.thread", { id: thread.id })) as ThreadView;
      const conversation = { thread_id: thread.id, route: view.route! };
      const read = () => call("inbox.reply_library", conversation) as Promise<InboxLibrary>;
      const title = "Collection";
      const signature = "Private signature of the shop";
      const unrelated = { title: "Holiday", body: "Unrelated saved reply" };
      const save = async (body: string) => {
        await call("inbox.save_reply_library", {
          conversation,
          expected: (await read()).revision,
          replies: [{ title, body }, unrelated],
          signature,
        });
      };
      const before = "Collect before 4 pm.";
      await save(before);
      const original = await read();
      const agent = (await call("agents.create", {
        name: "Orders",
        autonomy: "prepare",
        tools: ["inbox.*", "mail.*"],
      })) as Agent;
      const chat = (await call("conversations.create", { agent_ids: [agent.id] })) as Conversation;
      const when = "Update the saved pickup time for this shop.";
      const after = "Collect before 5 pm.";
      const tool = "inbox.propose_reply_change";
      const input = {
        conversation,
        connection_id,
        reply_revision: view.reply_revision,
        reply: { title, body: after },
      };
      app.ai.turns.push({
        when,
        steps: [() => ({ tool: { name: tool, input } }), () => ({ text: "Review the saved reply." })],
      });
      await call("messages.send", { conversation_id: chat.id, text: when });
      const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
      await expect
        .poll(pending)
        .toMatchObject([{ tool, facts: { account, content: (await read()).revision } }]);
      expect(JSON.stringify(await pending())).not.toContain(before);
      if (hi) {
        await page.setViewportSize({ width: 390, height: 760 });
        await page.addInitScript(() =>
          localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
        );
      }
      await app.open(page, "/approvals", ws);
      const card = page.getByRole("article").filter({ hasText: after });
      const confirm = card.getByRole("button", { name: hi ? "बदलाव सहेजें" : "Save changes", exact: true });
      await expect(confirm).toBeEnabled();
      await expect(card).toContainText(before);
      await expect(card).toContainText(account);
      await expect(card).not.toContainText(signature);
      await expect(card).not.toContainText(unrelated.body);
      expect(await read()).toEqual(original);
      const current = "Collect by appointment.";
      if (hi) {
        // Another owner updates the same wording while this card stays open.
        await save(current);
        await expect(card).toContainText("इनबॉक्स में सहेजे गए जवाब जाँचें और नया सुझाव माँगें।");
        await expect(confirm).toBeDisabled();
        await expect(card).not.toContainText(current);
        await expect(card).not.toContainText(before);
        await page.reload();
        await expect(card).toContainText("इनबॉक्स में सहेजे गए जवाब जाँचें और नया सुझाव माँगें।");
        await expect(confirm).toBeDisabled();
      } else {
        await confirm.click();
        await expect.poll(pending).toHaveLength(0);
      }
      const saved = await read();
      expect(saved.replies).toEqual([{ title, body: hi ? current : after }, unrelated]);
      expect(saved.signature).toBe(signature);
      expect(saved.account).toBe(account);
      expect(((await call("inbox.thread", { id: thread.id })) as ThreadView).messages).toHaveLength(1);
    } finally {
      await box.stop();
    }
  });
}

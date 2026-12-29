import type {
  Agent,
  Approval,
  Conversation,
  InboxLibrary,
  ReplyChange,
  ThreadView,
} from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

const account = "orders@studio.test";
const reply = { title: "Collection", body: "Collect by 5 pm." };
const other = { title: "Holiday", body: "We reopen on Monday." };
const signature = "धन्यवाद, स्टूडियो टीम";
const tool = "inbox.propose_reply_change";

const changes = [
  {
    name: "rename",
    input: { rename: { from: reply.title, to: "Pickup" } },
    replies: [{ ...reply, title: "Pickup" }, other],
    en: {
      when: "Rename the saved reply Collection to Pickup.",
      action: "Save changes",
      consequence: "Only the title changes for your team. The reply stays the same. Nothing is sent.",
    },
    hi: {
      when: "Collection जवाब का नाम बदलकर Pickup रखें।",
      action: "बदलाव सहेजें",
      consequence: "आपकी टीम के लिए सिर्फ़ शीर्षक बदलेगा। जवाब के शब्द वही रहेंगे। कुछ भी नहीं भेजा जाएगा।",
    },
  },
  {
    name: "remove",
    input: { remove: reply.title },
    replies: [other],
    en: {
      when: "Remove the saved reply Collection.",
      action: "Remove saved reply",
      consequence: "This saved reply will be removed for your team. Nothing is sent.",
    },
    hi: {
      when: "सहेजा गया जवाब Collection हटा दें।",
      action: "सहेजा गया जवाब हटाएँ",
      consequence: "आपकी टीम के सहेजे गए जवाबों में से यह जवाब हट जाएगा। कुछ भी नहीं भेजा जाएगा।",
    },
  },
  {
    name: "clear signature",
    input: { clear_signature: true },
    replies: [reply, other],
    en: {
      when: "Clear the signature on the orders mailbox.",
      action: "Clear signature",
      consequence: "The shared signature will be removed from this account. Nothing is sent.",
    },
    hi: {
      when: "ऑर्डर वाले ईमेल खाते से हस्ताक्षर हटा दें।",
      action: "हस्ताक्षर हटाएँ",
      consequence: "इस खाते से टीम के साझा हस्ताक्षर हट जाएँगे। कुछ भी नहीं भेजा जाएगा।",
    },
  },
] as const;

for (const change of changes) {
  for (const language of ["en", "hi"] as const) {
    const hi = language === "hi";
    const clear = "clear_signature" in change.input;
    const rename = "rename" in change.input;
    const stale = clear ? !hi : hi;
    const { when, action, consequence } = change[language];
    test(`chat reviews saved mail (${change.name}, ${language}) and ${stale ? "blocks a stale decision" : "saves only that change"}`, async ({
      app,
      page,
    }) => {
      const ws = await app.workspace("Fictional order desk");
      const call = (op: string, input: object = {}) => app.call(op, input, ws);
      const box = await organizationMailbox(account);
      try {
        const connection_id = await box.connect(app, ws);
        box.receive("Collection time");
        const { thread } = await filedEmail(app, ws, connection_id, "Collection time");
        const read = () => call("inbox.thread", { id: thread.id }) as Promise<ThreadView>;
        const view = await read();
        const conversation = { thread_id: thread.id, route: view.route! };
        const library = () => call("inbox.reply_library", conversation) as Promise<InboxLibrary>;
        const save = (expected: string, body: string, sign: string) =>
          call("inbox.save_reply_library", {
            conversation,
            expected,
            replies: [{ ...reply, body }, other],
            signature: sign,
          }) as Promise<InboxLibrary>;
        const original = await save((await library()).revision, reply.body, signature);
        const agent = (await call("agents.create", {
          name: "Orders",
          autonomy: "prepare",
          tools: ["inbox.*", "mail.*"],
        })) as Agent;
        const chat = (await call("conversations.create", { agent_ids: [agent.id] })) as Conversation;
        const policies = await call("permissions.list");
        const input: ReplyChange = {
          conversation,
          connection_id,
          reply_revision: view.reply_revision,
          ...change.input,
        };
        app.ai.asked = [];
        app.ai.turns.push({
          when,
          steps: [
            () => ({ tool: { name: tool, input } }),
            () => ({ text: hi ? "बदलाव जाँचें।" : "Review the change." }),
          ],
        });
        if (hi) {
          await page.setViewportSize({ width: 390, height: 760 });
          await page.addInitScript(() =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
          );
        }
        await app.open(page, `/chat/${chat.id}`, ws);
        const composer = page.getByRole("textbox", { name: /Orders/ });
        await composer.fill(when);
        await page.getByRole("button", { name: hi ? "भेजें" : "Send", exact: true }).click();
        const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
        await expect.poll(pending).toMatchObject([
          {
            tool,
            effect: rename ? "write" : "delete",
            actor: { kind: "agent", agent_id: agent.id },
            facts: {
              account,
              object_id: connection_id,
              content: original.revision,
              bound: expect.any(String),
            },
          },
        ]);
        const [request] = await pending();
        if (request?.actor.kind !== "agent") throw new Error("Missing agent proposal");
        const card = page.getByRole("article", {
          name: hi ? "टीम के लिए ईमेल का जवाब या हस्ताक्षर जाँचें" : "Review a shared email reply or signature",
        });
        const confirm = card.getByRole("button", { name: action, exact: true });
        await expect(confirm).toBeEnabled();
        await expect(card.getByText(account, { exact: true })).toBeVisible();
        await expect(card).toContainText(clear ? signature : reply.body);
        await expect(card).not.toContainText(clear ? reply.body : signature);
        await expect(card).not.toContainText(other.body);
        if (!clear) await expect(card.getByText(reply.title, { exact: true })).toBeVisible();
        if (rename) await expect(card.getByText("Pickup", { exact: true })).toBeVisible();
        await expect(card.getByText(consequence, { exact: true })).toBeVisible();
        expect(await library()).toEqual(original);
        if (stale) {
          const edit = "Manual replacement by the owner";
          const manual = await save(original.revision, clear ? reply.body : edit, clear ? edit : signature);
          const checkStale = async () => {
            await expect(card).toContainText(
              hi
                ? "इनबॉक्स में सहेजे गए जवाब जाँचें और नया सुझाव माँगें।"
                : "Check the saved replies in Inbox and ask for a new proposal.",
            );
            await expect(confirm).toBeDisabled();
            await expect(card).not.toContainText(clear ? signature : reply.body);
            await expect(card).not.toContainText(edit);
          };
          await checkStale();
          await page.reload();
          await checkStale();
          // A second client can still submit the decision it saw before the edit.
          await expect(
            call("approvals.answer", { id: request.id, approve: true, seen: request.facts.bound }),
          ).rejects.toThrow(/changed/i);
          expect(await library()).toEqual(manual);
        } else {
          await confirm.click();
          await expect.poll(() => call("approvals.get", { id: request.id })).toMatchObject({ state: "done" });
          expect(await pending()).toEqual([]);
          const saved = await library();
          expect(saved.revision).not.toBe(original.revision);
          expect(saved.replies).toEqual(change.replies);
          expect(saved.signature).toBe(clear ? "" : signature);
          expect(saved.account).toBe(account);
        }
        // The comparison belongs to the owner, not the shared approval or model context.
        expect(app.ai.asked.length).toBeGreaterThan(0);
        for (const text of [reply.body, other.body, signature]) {
          expect(JSON.stringify(request)).not.toContain(text);
          expect(JSON.stringify(app.ai.asked)).not.toContain(text);
        }
        expect(await call("permissions.list")).toEqual(policies);
        expect(await call("inbox.agent_mail", { id: request.actor.run_id })).toEqual([]);
        expect(await call("receipts.list")).toEqual([]);
        expect((await read()).messages).toEqual(view.messages);
      } finally {
        await box.stop();
      }
    });
  }
}

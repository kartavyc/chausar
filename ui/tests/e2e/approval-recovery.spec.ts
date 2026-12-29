import type { BrowserContext, Locator } from "@playwright/test";
import type { Answer, Approval, Conversation, Receipt } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";

async function loseApprovalReply(context: BrowserContext, id: string) {
  const answers: Answer[] = [];
  let dropped: Approval | undefined;
  await context.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    let answerId: number | undefined;
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "approvals.answer") {
        answers.push(frame.input);
        if (answers.length === 1) answerId = frame.id;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      // Only lose the reply once the engine has committed this exact decision.
      if (answerId !== undefined && frame.id === answerId && frame.ok?.id === id) {
        dropped = frame.ok;
        void socket.close();
      } else socket.send(raw);
    });
  });
  return { answers, dropped: () => dropped };
}

for (const hi of [false, true])
  for (const lostSmtpReply of [false, true])
    test(`after losing the approval reply, the owner reopens one ${lostSmtpReply ? "uncertain" : "confirmed"} email (${hi ? "Hindi" : "English"})`, async ({
      app,
      page,
      context,
    }) => {
      test.setTimeout(60_000);
      const ws = await app.workspace("Indigo Press");
      const call = (name: string, input: object = {}) => app.call(name, input, ws);
      const smtpReply = Promise.withResolvers<"confirm" | "disconnect">();
      const mail = await standInMail(smtpReply.promise);
      try {
        const from = "orders@press.test";
        const { connection_id } = (await call("connections.start", {
          connector: "mail",
          config: { plain: true },
          values: mail.values(from),
        })) as { connection_id: string };
        const input = {
          connection_id,
          to: "meera@example.test",
          subject: "Print order",
          text: "Your order is ready for collection.",
          key: "meera-order",
        };
        const other = { ...input, to: "asha@example.test", key: "asha-order" };
        const when = "Prepare both collection notices for review.";
        app.ai.turns.push({
          when,
          steps: [
            () => ({ tool: { name: "mail.send", input } }),
            () => ({ tool: { name: "mail.send", input: other } }),
            () => ({ text: "Please review the notices." }),
          ],
        });
        const chat = (await call("conversations.create", { title: "Collections" })) as Conversation;
        await call("messages.send", { conversation_id: chat.id, text: when });
        const pending = () => call("approvals.list", { state: "pending" }) as Promise<Approval[]>;
        await expect.poll(pending, { timeout: 15_000 }).toHaveLength(2);
        const requests = await pending();
        const asked = requests.find((a) => a.facts.recipient === input.to)!;
        const untouched = requests.find((a) => a.facts.recipient === other.to)!;
        expect(asked).toMatchObject({ tool: "mail.send", input, effect: "send" });
        expect(asked.facts.bound).toBeTruthy();
        const decision = () => call("approvals.get", { id: asked.id }) as Promise<Approval>;
        const receipts = () => call("receipts.list") as Promise<Receipt[]>;
        await desktopComputers(page, app, ws, []);
        if (hi)
          await context.addInitScript(() =>
            localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
          );
        const { answers, dropped } = await loseApprovalReply(context, asked.id);
        const queue = "http://tauri.localhost/approvals";
        await page.goto(queue);
        const send = { name: hi ? "भेजें" : "Send it", exact: true };
        const review = async (card: Locator) => {
          const draft = card.getByRole("region", { name: hi ? "ईमेल का मसौदा" : "Email draft" });
          await expect(draft).toBeVisible();
          for (const value of [from, input.to, input.subject, input.text])
            await expect(draft).toContainText(value);
          await expect(draft).not.toContainText(other.to);
        };
        const card = page.getByRole("article").filter({ hasText: input.to });
        await review(card);
        expect(mail.sent).toEqual([]);
        expect(await receipts()).toEqual([]);
        await card.getByRole("button", send).click();
        await expect.poll(dropped).toMatchObject({ id: asked.id, state: "approved", input });
        await expect.poll(receipts).toMatchObject([{ state: "sending", attempts: 1, request: input }]);
        const receipt = (await receipts())[0]!;
        await expect.poll(() => mail.sent).toMatchObject([{ from, to: [input.to] }]);
        expect(mail.sent[0]!.data).toContain("Subject: " + input.subject);
        expect(mail.sent[0]!.data).toContain(input.text);
        const sent = hi ? "भेजा गया" : "Sent";
        const row = page.getByRole("listitem").filter({ hasText: input.to });
        const waiting = hi ? "मंज़ूरी मिली, नतीजे का इंतज़ार है" : "Approved, awaiting result";
        await expect(row.getByText(waiting, { exact: true }).filter({ visible: true })).toBeVisible();
        await expect(row.getByText(sent, { exact: true })).toHaveCount(0);

        smtpReply.resolve(lostSmtpReply ? "disconnect" : "confirm");
        const outcome = lostSmtpReply
          ? { state: "failed", result: { code: "uncertain", data: { receipt_id: receipt.id } } }
          : { state: "done", result: { receipt_id: receipt.id } };
        await expect.poll(decision).toMatchObject(outcome);
        const audit = [
          {
            id: receipt.id,
            key: "mail.send:" + input.key,
            tool: "mail.send",
            state: lostSmtpReply ? "uncertain" : "confirmed",
            attempts: 1,
            request: input,
          },
        ];
        expect(await receipts()).toMatchObject(audit);
        await page.close();
        await app.kill();
        await app.restart();

        const reopened = await context.newPage();
        await reopened.goto(queue);
        const check = hi ? "कृपया जाँचें" : "Please check";
        const answered = reopened.getByRole("listitem").filter({ hasText: input.to });
        const status = lostSmtpReply ? check : sent;
        await expect(answered.getByText(status, { exact: true }).filter({ visible: true })).toBeVisible();
        await answered.getByRole("button").click();
        await expect(reopened).toHaveURL((url) => url.searchParams.get("panel") === "approval:" + asked.id);
        const details = reopened.locator("[data-panel]").getByRole("article");
        await review(details);
        await expect(details.getByRole("button", send)).toHaveCount(0);
        await expect(details.getByText(status, { exact: true })).toBeVisible();
        await expect(details.getByText(lostSmtpReply ? sent : check, { exact: true })).toHaveCount(0);
        if (lostSmtpReply) {
          await expect(
            details.getByRole("button", { name: hi ? "हाँ, हुआ था" : "Yes, it happened" }),
          ).toBeVisible();
          await expect(
            details.getByRole("button", { name: hi ? "नहीं, नहीं हुआ" : "No, it did not" }),
          ).toBeVisible();
        }
        await reopened.goto("http://tauri.localhost/activity?view=outside");
        await reopened.getByRole("listitem").filter({ hasText: input.to }).getByRole("button").click();
        await expect(reopened).toHaveURL((url) => url.searchParams.get("panel") === "receipt:" + receipt.id);
        const proof = reopened.locator("[data-panel]");
        const done = hi ? "हो गया" : "Done";
        await expect(proof.getByText(lostSmtpReply ? check : done, { exact: true })).toBeVisible();
        for (const value of [input.to, input.subject, input.text, connection_id])
          await expect(proof).toContainText(value);
        expect(await decision()).toMatchObject({
          ...outcome,
          id: asked.id,
          input,
          facts: { bound: asked.facts.bound, recipient: input.to },
        });
        expect(await call("approvals.list")).toHaveLength(2);
        expect(await pending()).toMatchObject([
          { id: untouched.id, input: other, facts: { bound: untouched.facts.bound } },
        ]);
        expect(await receipts()).toMatchObject(audit);
        expect(answers).toEqual([{ id: asked.id, approve: true, seen: asked.facts.bound, remember: "no" }]);
        expect(mail.sent).toHaveLength(1);
      } finally {
        smtpReply.resolve("disconnect");
        await mail.stop();
      }
    });

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Approval, Facts, Shown } from "@/contracts";
import { answerOf } from "@/features/approvals/answer";
import { EmailReview, emailKind } from "@/features/approvals/email";
import { EditMessage, messageFields, sameMessageReview } from "@/features/approvals/message-fields";
import { prefs } from "@/kit/prefs";

const initial = prefs.get();
afterEach(() => prefs.set(initial));

function review(action: string, fields: string, rows: Shown[]) {
  return {
    id: "ask",
    tool: "mcp.studio." + action,
    effect: "send",
    facts: {
      effect: "send",
      connector: "mcp",
      object_id: "access",
      bound: "original",
      shown: [
        { label: "Server", text: "Studio" },
        { label: "MCP action", text: action, digest: "installation" },
        ...rows,
        { label: "Message fields", text: fields },
        { label: "Thread", text: "keep", written: true },
      ],
    },
  } as Approval;
}

const mail = {
  recipients: ["first@example.test", "second@example.test"],
  cc: "copy@example.test",
  bcc: ["private@example.test"],
  subject: "Same",
  messageBody: "Same",
  replyThreadId: "keep",
  includeSignature: false,
  attachments: [],
};
const a = review("send_email", "recipients, cc, bcc, subject, messageBody", [
  { label: "To", text: mail.recipients.join(", ") },
  { label: "Cc", text: mail.cc },
  { label: "Bcc", text: mail.bcc.join(", ") },
  { label: "Subject", text: mail.subject },
  { label: "Message", text: mail.messageBody },
]);
const chat = { channelId: "C1", message: "One", threadTs: "keep" };
const b = review("teams_post_message", "channelId, message", [
  { label: "Chat channel", text: chat.channelId },
  { label: "Message", text: chat.message },
]);
const change = (facts: Facts, label: string, patch: Partial<Shown>): Facts => ({
  ...facts,
  bound: "updated",
  shown: facts.shown?.map((row) => (row.label === label ? { ...row, ...patch } : row)),
});

it("edits only mapped fields, preserving each list and the thread in the exact one-time answer", () => {
  const editor = messageFields(a, mail)!;
  expect(editor.fields.map((f) => f.key)).toEqual(["recipients", "cc", "bcc", "subject", "messageBody"]);
  const edit = renderToStaticMarkup(<EditMessage fields={editor.fields} input={mail} onChange={() => {}} />);
  expect(edit).toContain("To 2");
  expect(edit).toContain("private@example.test");
  expect(edit).not.toContain("keep");
  expect(edit).toContain("<textarea");
  const input = { ...mail, recipients: ["first@example.test", "new@example.test"], messageBody: "Revised" };
  const fresh = change(change(a.facts, "To", { text: input.recipients.join(", ") }), "Message", {
    text: input.messageBody,
  });
  expect(sameMessageReview(a, mail, input, fresh)).toBe(true);
  expect(answerOf(a, mail, input, { approve: true }, fresh.bound)).toMatchObject({
    id: "ask",
    approve: true,
    remember: "no",
    seen: "updated",
    input: { ...mail, recipients: input.recipients, messageBody: "Revised" },
  });
  expect(answerOf(a, mail, input, { approve: false }, fresh.bound).input).toBeUndefined();
  expect(sameMessageReview(a, mail, { ...input, replyThreadId: "other" }, fresh)).toBe(false);
  expect(sameMessageReview(a, mail, { ...input, bcc: mail.bcc[0] }, fresh)).toBe(false);
  expect(sameMessageReview(a, mail, { ...input, recipients: input.recipients.join(", ") }, fresh)).toBe(
    false,
  );
});

it("shows a channel, action and thread in both languages without claiming a sender or inventing a subject", () => {
  expect(emailKind(b)).toBe("chat");
  for (const language of ["en", "hi"] as const) {
    prefs.set({ ...initial, language });
    const panel = renderToStaticMarkup(<EmailReview approval={b} />);
    const edit = renderToStaticMarkup(
      <EditMessage fields={messageFields(b, chat)!.fields} input={chat} onChange={() => {}} />,
    );
    for (const value of [
      "C1",
      "One",
      "keep",
      "teams_post_message",
      language === "hi" ? "चैट चैनल" : "Chat channel",
    ])
      expect(panel).toContain(value);
    expect(edit).toContain(language === "hi" ? "चैट चैनल" : "Chat channel");
    expect(edit).not.toContain("keep");
    expect(panel).not.toMatch(/No subject|विषय नहीं है|Gmail/);
  }
});

it("rejects ambiguous labels, alias changes, generic fallback and a changed action, account, schema or route", () => {
  const input = { ...chat, channelId: "C2" };
  const fresh = change(b.facts, "Chat channel", { text: "C2" });
  expect(sameMessageReview(b, chat, input, fresh)).toBe(true);
  expect(messageFields(b, { ...chat, channel: "C1" })).toBeUndefined();
  expect(messageFields(b, { ...chat, text: "One" })).toBeUndefined();
  expect(messageFields({ ...b, effect: "read" }, chat)).toBeUndefined();
  for (const facts of [
    b.facts,
    { ...fresh, bound: null },
    { ...fresh, shown: [] },
    { ...fresh, object_id: "different" },
    { ...fresh, content: "other-route" },
    { ...fresh, effect: "read" as const },
    change(fresh, "Server", { text: "Different" }),
    change(fresh, "MCP action", { text: "send_email" }),
    change(fresh, "MCP action", { digest: "changed" }),
    change(fresh, "Message fields", { text: "channelId, threadTs" }),
    change(fresh, "Message fields", { written: true }),
    change(fresh, "Message", { written: true }),
    { ...fresh, shown: [...fresh.shown!, { label: "Message", text: "One" }] },
  ])
    expect(sameMessageReview(b, chat, input, facts)).toBe(false);
  const untrusted = {
    ...b,
    facts: { ...b.facts, shown: b.facts.shown?.map((row) => ({ ...row, written: true })) },
  };
  expect(emailKind(untrusted)).toBeUndefined();
  expect(messageFields(untrusted, chat)).toBeUndefined();
});

import { Tooltip } from "radix-ui";
import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Receipt } from "@/contracts";
import ReceiptPanel from "@/features/activity/receipt-panel";
import { prefs } from "@/kit/prefs";

const { read, owner } = vi.hoisted(() => ({ read: vi.fn(), owner: vi.fn() }));
vi.mock("@/engine", () => ({ useOp: read, useAction: () => ({}) }));
vi.mock("@/shell/role", () => ({ useOwner: owner }));
vi.mock("@/shell/panel", () => ({ Panel: ({ children }: { children: ReactNode }) => children }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: () => null,
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

const request = {
  to: "orders@bindery.test",
  cc: "billing@bindery.test",
  subject: "Re: Quote request BK267",
  text: "Here is the revised quote for 15 journals.\n\nPaper Workshop",
  attachments: [{ name: "BK267.docx", base64: "UEsDBBQAAAAI", bytes: [123, 234] }],
  mailbox: "internal-hash",
  connection_id: "private-id",
};
function show(changes: Partial<Receipt> = {}, isOwner = true) {
  const receipt: Receipt = {
    id: "receipt",
    key: "mail.send:inbox:message",
    tool: "mail.send",
    summary: "Send an email",
    state: "uncertain",
    attempts: 1,
    created_at: 1,
    updated_at: 2,
    request,
    ...changes,
  };
  read.mockReturnValue({ data: receipt });
  owner.mockReturnValue(isOwner);
  return renderToStaticMarkup(
    <Tooltip.Provider>
      <ReceiptPanel id={receipt.id} />
    </Tooltip.Provider>,
  );
}

it("shows the attempted email and the decision without exposing the raw receipt", () => {
  const html = show();
  expect(html).toMatch(/<h3[^>]*>What was attempted<\/h3>/);
  const text = html.replace(/<[^>]+>/g, "");
  expect(text).toContain("Toorders@bindery.testCcbilling@bindery.testSubjectRe: Quote request BK267");
  expect(text).toContain("AttachmentsBK267.docx");
  expect(text).toContain(request.text);
  expect(text).toContain("Yes, it happened");
  expect(text).toContain("No, it did not");
  expect(html).not.toMatch(/What was sent|Try again|Resend|<pre|base64|UEsDB|bytes|internal-hash|private-id/);
});

it("keeps blind copies separate for the owner and hides unrecognized data in both languages", () => {
  prefs.set({ ...original, language: "hi" });
  const mail = {
    tool: "gmail.send",
    request: {
      ...request,
      bcc: "private@example.test",
      attachments: [null, { name: { raw: "raw-provider-payload" } }],
    },
    response: { raw: "raw-provider-payload" },
  };
  const html = show(mail);
  expect(html).toContain("क्या भेजने की कोशिश की गई");
  expect(html).toContain("प्रतिलिपि (Cc)");
  expect(html).toContain("गुप्त प्रतिलिपि (Bcc)");
  expect(html).toContain("private@example.test");
  expect(html).not.toMatch(/raw-provider-payload|<pre|What was sent/);
  expect(show(mail, false)).not.toContain("private@example.test");
  expect(show({ request: {}, key: "" }, false)).not.toContain(request.to);
});

it("keeps the confirmed heading, with raw request and response details only for other operations", () => {
  const mail = show({ tool: "outlook.send", state: "confirmed", response: { raw: "raw-provider-payload" } });
  expect(mail).toContain("What was sent");
  expect(mail).toContain("BK267.docx");
  expect(mail).not.toMatch(/<pre|UEsDB|raw-provider-payload|Did this happen/);
  const http = show({ tool: "workflows.http", request: { order: 2 }, response: { accepted: true } });
  expect(http).toContain("What was sent");
  expect(http).toContain("order");
  expect(http).toContain("What came back");
  expect(http).toContain("accepted");
});

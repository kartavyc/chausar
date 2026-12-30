import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import type { Message } from "@/contracts";
import { draftStore, park, quotedDraft } from "@/features/chat/drafts";
import { FormAnswers, useFormAnswer } from "@/features/chat/form-answer";

const words = "Packing\nLabel: @sample";
const quote = quotedDraft("", words).trimEnd();
const reply: Message = {
  id: "reply",
  workspace_id: "studio",
  conversation_id: "cartons",
  reply_to: "form",
  seq: 3,
  sender: { kind: "owner" },
  state: "complete",
  parts: [{ type: "text", text: quote }],
  pinned: false,
  reactions: [],
  created_at: 30,
  updated_at: 30,
};

function Status() {
  const { answer, replied } = useFormAnswer("form", words);
  return answer ?? (replied ? "other reply" : "open");
}

function read(messages: Message[], draft = draftStore(null)) {
  return renderToStaticMarkup(
    <FormAnswers value={{ draft, messages, mine: (sender) => sender.kind === "owner" }}>
      <Status />
    </FormAnswers>,
  );
}

it("recognizes complete quoted answers only in my reply to this message", () => {
  expect(read([reply])).toBe("sent");
  expect(read([{ ...reply, reply_to: "different" }])).toBe("open");
  expect(read([{ ...reply, state: "failed" }])).toBe("open");
  expect(read([{ ...reply, sender: { kind: "person", device_id: "other" } }])).toBe("open");
  expect(read([{ ...reply, parts: [{ type: "text", text: quote + " revised" }] }])).toBe("other reply");
  expect(read([{ ...reply, parts: [{ type: "text", text: "Review\n\n" + quote + "\n\nThanks" }] }])).toBe(
    "sent",
  );
});

it("tracks an unsent or parked draft without treating either as sent", () => {
  const draft = draftStore(null);
  draft.set({ ...draft.get(), text: quotedDraft("Earlier note", words) });
  expect(read([], draft)).toBe("quote");
  draft.set({ ...draft.get(), replyTo: "form" });
  expect(read([], draft)).toBe("reply");
  park(draft, true);
  expect(read([], draft)).toBe("saved");
  draft.set({ ...draft.get(), saved: [] });
  expect(read([], draft)).toBe("open");
});

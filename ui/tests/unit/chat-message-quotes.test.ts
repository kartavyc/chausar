import { describe, expect, it } from "vitest";
import type { Message } from "../../src/contracts";
import {
  excerpt,
  messageQuotes,
  pickPassage,
  quoteSource,
  quoteTextFits,
  readQuotes,
  withoutPassage,
} from "../../src/features/chat/message-quote-range";

const original = "पहला 📎\nThen @everyone.";
const message = {
  id: "msg_source",
  state: "complete",
  updated_at: 123,
  sender: { kind: "owner" },
  parts: [{ type: "text", text: original }],
} as Message;

describe("Checked message passages", () => {
  it("matches Unicode and multiline ranges exactly and cannot split a character", () => {
    const start = original.indexOf("📎");
    const words = original.slice(start);
    const quote = pickPassage(message, 0, start, original.length)!;
    expect(quote.start).toBe(new TextEncoder().encode(original.slice(0, start)).length);
    expect(excerpt(message, quote)).toBe(words);
    expect(excerpt(message, { ...quote, start: quote.start + 1 })).toBeUndefined();
    expect(pickPassage(message, 0, start, start + 1)).toBeUndefined();
    expect(pickPassage(message, 0, 1, 1)).toBeUndefined();
  });

  it("keeps a comment with its passage and never stores the source words in the draft", () => {
    const first = { ...pickPassage(message, 0, 0, 4)!, comment: "First comment" };
    const second = { ...pickPassage(message, 0, 5, original.length)!, comment: "Second comment" };
    const restored = readQuotes([{ ...first, text: original }, second])!;
    expect(restored).toEqual([first, second]);
    expect(JSON.stringify(restored)).not.toContain(original);
    expect(excerpt({ ...message, updated_at: 124 }, first)).toBeUndefined();
    expect(withoutPassage(restored, 0, "My reply", true)).toEqual({
      text: "My reply\n\nFirst comment",
      quotes: [second],
    });
    expect(withoutPassage(restored, 1, "My reply", false)).toEqual({ text: "My reply", quotes: [first] });
  });

  it("ignores an erased note, in-progress reply and human-only correspondence", () => {
    expect(quoteSource({ ...message, parts: [{ type: "note", text: "Erased" }] })).toEqual([]);
    expect(quoteSource({ ...message, state: "writing" })).toEqual([]);
    expect(
      quoteSource({ ...message, parts: [...message.parts, { type: "team_post", text: original }] }),
    ).toEqual([]);
  });

  it("enforces the count and comment budget and decodes a sent part with no comment", () => {
    const quote = pickPassage(message, 0, 0, original.length)!;
    expect(readQuotes(Array(11).fill(quote))).toBeUndefined();
    expect(readQuotes([{ ...quote, comment: "a".repeat(501) }])).toBeUndefined();
    expect(quoteTextFits("x".repeat(400_000), [quote])).toBe(true);
    expect(quoteTextFits("x".repeat(400_000), [{ ...quote, comment: "additional" }])).toBe(false);
    const { comment: _comment, ...reference } = quote;
    const parts = [{ type: "message_quote", quote: reference }] as unknown as Message["parts"];
    expect(messageQuotes(parts)).toEqual([quote]);
  });
});

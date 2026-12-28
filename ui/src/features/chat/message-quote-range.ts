import type { Message, Part } from "@/contracts";

export const maxQuotes = 10;
export const maxPassage = 2_000;
export const maxComment = 500;
const maxMessage = 400_000;
const utf8 = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export type CheckedQuote = {
  message_id: string;
  revision: number;
  part: number;
  start: number;
  end: number;
  comment: string;
};

export function quoteKey({ message_id, revision, part, start, end }: CheckedQuote) {
  return JSON.stringify([message_id, revision, part, start, end]);
}

export function quoteSource(message: Message) {
  if (
    message.state !== "complete" ||
    message.sender.kind === "chausar" ||
    message.parts.some((part) => part.type === "team_post")
  )
    return [];
  return message.parts.flatMap((part, index) =>
    part.type === "text" && part.text.trim() ? [{ index, text: part.text }] : [],
  );
}

export function pickPassage(message: Message, part: number, start: number, end: number) {
  const text = quoteSource(message).find((block) => block.index === part)?.text;
  if (!text || start < 0 || end <= start || end > text.length) return;
  const selection = text.slice(start, end);
  // Round-trip to reject a range that splits an emoji or another surrogate pair.
  if (
    !selection.trim() ||
    selection.length > maxPassage ||
    decoder.decode(utf8.encode(selection)) !== selection
  )
    return;
  const offset = utf8.encode(text.slice(0, start)).length;
  const quote: CheckedQuote = {
    message_id: message.id,
    revision: message.updated_at,
    part,
    start: offset,
    end: offset + utf8.encode(selection).length,
    comment: "",
  };
  return quote;
}

export function excerpt(message: Message, quote: CheckedQuote) {
  if (message.id !== quote.message_id || message.updated_at !== quote.revision) return;
  const text = quoteSource(message).find((block) => block.index === quote.part)?.text;
  if (!text) return;
  const bytes = utf8.encode(text);
  if (quote.end > bytes.length) return;
  try {
    const words = decoder.decode(bytes.subarray(quote.start, quote.end));
    if (words.trim() && words.length <= maxPassage) return words;
  } catch {
    // The range crossed a UTF-8 character boundary.
  }
}

function isQuote(value: unknown): value is CheckedQuote {
  if (!value || typeof value !== "object") return false;
  const q = value as CheckedQuote;
  return (
    typeof q.message_id === "string" &&
    /^[a-zA-Z0-9_-]{1,128}$/.test(q.message_id) &&
    Number.isSafeInteger(q.revision) &&
    [q.part, q.start, q.end].every((n) => Number.isInteger(n) && n >= 0 && n <= 0xffffffff) &&
    q.end > q.start &&
    q.end - q.start <= maxPassage * 4 &&
    typeof q.comment === "string" &&
    q.comment.length <= maxComment
  );
}

export function readQuotes(value: unknown): CheckedQuote[] | undefined {
  if (!Array.isArray(value) || value.length === 0 || value.length > maxQuotes || !value.every(isQuote))
    return;
  return value.map(({ message_id, revision, part, start, end, comment }) => ({
    message_id,
    revision,
    part,
    start,
    end,
    comment,
  }));
}

export function messageQuotes(parts: readonly Part[]): CheckedQuote[] {
  return parts.flatMap((part) => {
    if (String(part.type) !== "message_quote" || !("quote" in part)) return [];
    const value = part.quote;
    if (!value || typeof value !== "object") return [];
    const quote = { comment: "", ...value };
    return isQuote(quote) ? [quote] : [];
  });
}

export function quoteTextFits(text: string, quotes: readonly CheckedQuote[]) {
  const words = [...quotes.map(({ comment }) => comment.trim()), text.trim()].filter(Boolean).join("\n\n");
  return utf8.encode(words).length <= maxMessage;
}

export function withoutPassage(
  quotes: readonly CheckedQuote[],
  index: number,
  text: string,
  keepComment: boolean,
) {
  const comment = keepComment ? quotes[index]?.comment.trim() : "";
  return {
    quotes: quotes.filter((_, i) => i !== index),
    text: comment ? [text.trimEnd(), comment].filter(Boolean).join("\n\n") : text,
  };
}

import { test, expect } from "vitest";
import { replyWords } from "../../src/features/content/reply-words";
import type { Message } from "../../src/contracts";
const example = (text: string) =>
  ({ state: "complete", sender: { kind: "agent" }, parts: [{ type: "text", text }] }) as Message;
test("only the visible prose of a finished assistant reply is offered", () => {
  const m = example("## Headline\n\n[Click here](https://example.test/secret)\n\n~~~chart\nhidden,20\n~~~");
  expect(replyWords(m)).toBe("Headline\nClick here");
  expect(replyWords({ ...m, sender: { kind: "owner" } })).toBe("");
  expect(replyWords({ ...m, state: "writing" })).toBe("");
  expect(replyWords({ ...m, state: "stopped" })).toBe("");
  expect(replyWords(example("~~~html\n<p>body</p>\n~~~"))).toBe("");
  expect(replyWords(example("x".repeat(65000)))).toBe("");
});

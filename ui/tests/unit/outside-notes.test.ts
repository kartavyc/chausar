import { expect, test } from "vitest";
import { noteResults } from "../../src/features/agents/outside-notes";

test("only copy plain text, even with extra fields, links or suggested actions", () => {
  expect(
    noteResults({
      structured: {
        results: [
          { memory: "The room is upstairs.", action: "send" },
          { text: "The room is upstairs." },
          { uri: "https://example.com" },
          null,
        ],
      },
    }),
  ).toEqual(["The room is upstairs."]);
  expect(noteResults({ text: '{"results":[{"text":"Weekly classes"}]}' })).toEqual(["Weekly classes"]);
  expect(noteResults({ text: "Notes: 6 pm" })).toEqual(["Notes: 6 pm"]);
  expect(noteResults({ structured: [], text: "No results were found" })).toEqual([]);
  expect(noteResults({ structured: { results: [{ text: "a".repeat(2100) }] } })).toEqual([]);
  expect(
    noteResults({ structured: Array.from({ length: 1000 }, (_, n) => ({ text: "Result " + n })) }),
  ).toHaveLength(20);
});

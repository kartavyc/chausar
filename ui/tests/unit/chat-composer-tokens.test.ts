import { describe, expect, it } from "vitest";
import { completionAt, readMentions } from "../../src/features/chat/composer-tokens";
import { unfinishedSearch } from "../../src/features/chat/reserved";

describe("Composer tokens", () => {
  it("recognizes completion only at a collapsed caret and ignores addresses and paths", () => {
    const text = "Check @nila after lunch";
    expect(completionAt(text, 11, 11)).toEqual({ mark: "@", typed: "nila", start: 6, end: 11 });
    expect(completionAt(text, 11, 17)).toBeUndefined();
    for (const ordinary of [
      "email@studio.com",
      "/folder/notes",
      "Use https://studio.com/a",
      "> Please tell @nila",
      "Use ` command @nila",
    ]) {
      expect(completionAt(ordinary, ordinary.length, ordinary.length)).toBeUndefined();
    }
  });

  it("keeps unfinished explicit skill and slash searches out of a send", () => {
    for (const [prefix, kind] of [
      ["/tool", "tool"],
      ["/file", "file"],
      ["@skill", "skill"],
    ]) {
      const text = `Find ${prefix}:draft after lunch`;
      const found = unfinishedSearch(text)!;
      expect(found.kind).toBe(kind);
      expect(text.slice(found.start, found.end)).toBe(prefix + ":draft");
      expect(unfinishedSearch(`Use \`${prefix}:draft\` as an example`)).toBeUndefined();
      expect(unfinishedSearch(`> Try ${prefix}:draft if you need it`)).toBeUndefined();
    }
  });

  it("keeps stored agent identities by ID even when labels overlap", () => {
    const first = { id: "a1", label: "Nila" };
    const second = { id: "a2", label: "Nila", name: "Nila" };
    expect(readMentions(undefined)).toBeUndefined();
    expect(readMentions([{ ...first, unrelated: true }, second])).toEqual([first, second]);
    expect(readMentions([first, first, { label: "Nila" }])).toEqual([
      first,
      { id: "", label: "" },
      { id: "", label: "" },
    ]);
  });

  it("keeps letters and combining marks in a Hindi picker query", () => {
    const text = "जाँच करें @मीरा";
    expect(completionAt(text, text.length, text.length)).toEqual({
      mark: "@",
      typed: "मीरा",
      start: text.indexOf("@"),
      end: text.length,
    });
  });
});

import { describe, expect, it } from "vitest";
import type { RequestedTool } from "../../src/contracts";
import { completionAt, readMentions, requestedSelections } from "../../src/features/chat/composer-tokens";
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

  it("keeps both reviewed choices when the mentions match their recipient", () => {
    const skill = { id: "skill", agent: "reviewer", name: "review", revision: "version-two" };
    const tool: RequestedTool = {
      agent_id: "reviewer",
      server_id: "account",
      access_id: "grant",
      tool: "mcp.notes.lookup",
      effect: "fetch",
    };
    const bound = {
      to: ["reviewer"],
      skills: ["skill"],
      expect_skills: ["version-two"],
      requested_tool: tool,
    };
    expect(requestedSelections("reviewer", ["reviewer"], skill, tool)).toEqual(bound);
    expect(requestedSelections("reviewer", [], skill, tool)).toEqual(bound);
    expect(requestedSelections("reviewer", ["reviewer", "helper"], skill, tool)).toBeUndefined();
    expect(requestedSelections("reviewer", [], { ...skill, agent: "helper" }, tool)).toBeUndefined();
    expect(requestedSelections("reviewer", [], skill, { ...tool, agent_id: "helper" })).toBeUndefined();
    expect(requestedSelections(undefined, ["reviewer"], skill, tool)).toBeUndefined();
    expect(requestedSelections(undefined, ["reviewer", "helper"])).toEqual({ to: ["reviewer", "helper"] });
  });
});

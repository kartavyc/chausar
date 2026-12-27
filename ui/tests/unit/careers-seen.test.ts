import { describe, expect, it } from "vitest";
import { diff } from "@/features/careers/seen";

describe("diff", () => {
  it("keeps what is the same and marks the rest", () => {
    expect(diff(["a", "b", "c"], ["a", "x", "c"])).toEqual([
      { kind: "same", text: "a" },
      { kind: "removed", text: "b" },
      { kind: "added", text: "x" },
      { kind: "same", text: "c" },
    ]);
  });
  it("handles nothing before", () => {
    expect(diff([], ["a"])).toEqual([{ kind: "added", text: "a" }]);
  });
});

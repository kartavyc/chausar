import { describe, expect, it } from "vitest";
import { changedAfterYes } from "@/features/approvals/again";

const ended = (result: unknown, state = "failed") => changedAfterYes({ state, result } as never);

describe("an approval that changed after the yes", () => {
  it("is told apart from one that did not work", () => {
    expect(ended({ code: "conflict", message: "x", data: { changed: "price" } })).toBe("price");
    // The tool itself may also find a conflict, and then it has its own words for it.
    expect(ended({ code: "conflict", message: "Somebody else changed this file." })).toBeUndefined();
    expect(ended({ code: "internal", data: { changed: "price" } })).toBeUndefined();
    expect(ended({ code: "conflict", data: { changed: "price" } }, "done")).toBeUndefined();
    expect(ended(null)).toBeUndefined();
  });
});

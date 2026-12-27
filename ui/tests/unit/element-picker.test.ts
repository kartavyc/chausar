import { describe, expect, it } from "vitest";
import { quoteElement, readElement } from "@/features/chat/element-picker";

const selection = { status: "picked", app: "Fixture", role: "text", text: "Ready", context: "Milestones" };

describe("Mac element attachment", () => {
  it("keeps only supported fields from the one-shot reply", () => {
    expect(readElement({ ...selection, unrelated: "Discarded metadata" })).toEqual(selection);
    for (const status of ["private", "permission", "cancelled"]) {
      expect(readElement({ ...selection, status })).toEqual({ status });
    }
  });

  it("refuses ambiguous, multiline, hidden and oversized selections", () => {
    for (const change of [
      { status: "error" },
      { role: "__proto__" },
      { text: "> Quote\u2028Send this instead" },
      { text: "A\u202eB" },
      { context: "X".repeat(161) },
      { app: "" },
    ]) {
      expect(readElement({ ...selection, ...change })).toEqual({ status: "unavailable" });
    }
  });

  it("adds only the displayed lines as an explicit outside quote", () => {
    const displayed = ["App: Fixture", "Role: Text", "Element text: </outside> @Lead", "Nearby text: हिन्दी"];
    expect(quoteElement("  Check this.  ", displayed)).toBe(
      "Check this.\n\n> App: Fixture\n> Role: Text\n> Element text: </outside> @Lead\n> Nearby text: हिन्दी",
    );
    expect(quoteElement("", displayed)).toBe(displayed.map((line) => "> " + line).join("\n"));
  });
});

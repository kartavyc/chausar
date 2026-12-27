import { describe, expect, it } from "vitest";
import type { ToolPart } from "@/engine";
import { type Step, summary, told } from "@/features/chat/steps";

const step = (title: string, more: Partial<ToolPart> = {}) =>
  ({ type: "tool", call: title, name: "x.y", title, state: "done", ...more }) as Step;

describe("a line for what an agent did", () => {
  it("prefers the call's own summary to the operation's title", () => {
    expect(told({ title: "Find records", summary: "Found 3 late invoices" })).toBe("Found 3 late invoices");
    expect(told({ title: "Find records", summary: "  " })).toBe("Find records");
    expect(told({ title: "Find records" })).toBe("Find records");
  });
  it("keeps the capital of a name a summary begins with", () => {
    expect(
      summary([step("Read a file"), step("Find records", { summary: "Asha Traders owes ₹29,500" })]),
    ).toBe("Read a file and Asha Traders owes ₹29,500");
    expect(summary([step("Read a file"), step("List files")])).toBe("Read a file and list files");
  });
  it("says repeated work once and counts the rest", () => {
    expect(summary([step("Read a file"), step("Read a file")])).toBe("Read a file");
    expect(summary([step("A one"), step("B two"), step("C three"), step("D four")])).toBe(
      "A one, b two and 2 more steps",
    );
  });
  it("says what it is doing now, and what it waits for, before what is done", () => {
    expect(summary([step("Read a file"), step("Send it", { state: "running" })])).toBe("Send it");
    expect(summary([step("Send it", { state: "waiting" })])).toBe("Waiting for your answer: send it");
  });
});

import { describe, expect, it } from "vitest";
import { callProgress, validCallLimit, workCost } from "@/features/agents/work-budget";

describe("tool call limits", () => {
  it("accepts whole totals in range and only above previous usage", () => {
    expect(validCallLimit("1")).toBe(true);
    expect(validCallLimit(" 87 ", 86)).toBe(true);
    expect(validCallLimit("4294967295")).toBe(true);
    for (const raw of [
      "",
      " ",
      "0",
      "0.1",
      "-2",
      "4.5",
      "01e3",
      "NaN",
      "4294967296",
      "99999999999999999999",
    ]) {
      expect(validCallLimit(raw)).toBe(false);
    }
    expect(validCallLimit("87", 87)).toBe(false);
    expect(validCallLimit("20", 87)).toBe(false);
    expect(callProgress(50, 90)).toBe("50 of 90");
    expect(callProgress(3)).toBe("3");
  });
  it("distinguishes missing, partial and known zero prices", () => {
    expect(workCost({ cost_complete: true })).toBe("cost not known");
    expect(workCost({ cost_micros: 0 })).toBe("cost not known");
    expect(workCost({ cost_micros: 0, cost_complete: false })).toBe("cost not known");
    expect(workCost({ cost_micros: 0, cost_complete: true })).toContain("0.00");
    expect(workCost({ cost_micros: 40000, cost_complete: false })).toContain("cost is not known");
    expect(workCost({ cost_micros: 40, cost_complete: true })).toBe("under 1 cent");
  });
});

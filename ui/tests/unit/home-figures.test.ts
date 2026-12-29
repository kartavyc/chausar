import { describe, expect, it } from "vitest";
import { amounts, samePayments } from "@/features/home/figures";

describe("Today figures", () => {
  const INR = { currency: "INR", minor: 800025, ids: ["pm_a", "pm_b"] };
  const JPY = { currency: "JPY", minor: 300, ids: ["pm_c"] };
  it("shows minor units in each currency separately and suppresses empty figures", () => {
    const line = amounts({ INR, JPY, USD: { currency: "USD", minor: 0, ids: [] } });
    expect(line).toContain("₹8,000.25");
    expect(line).toContain("300");
    expect(line).not.toContain("$");
    expect(amounts({})).toBe("");
  });
  it("only combines today's receipts with the last visit when every record matches", () => {
    expect(samePayments({ INR, JPY }, { JPY, INR: { ...INR, ids: ["pm_b", "pm_a"] } })).toBe(true);
    expect(samePayments({ INR }, { INR: { ...INR, ids: ["pm_b", "pm_d"] } })).toBe(false);
    expect(samePayments({ INR }, { INR: { ...INR, minor: 800024 } })).toBe(false);
    expect(samePayments({ INR }, { INR, JPY })).toBe(false);
  });
});

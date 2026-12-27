import { expect, it } from "vitest";
import { parseMoney } from "@/kit/field";

const inr = (t: string) => parseMoney(t, "INR")?.minor ?? null;

it("reads an amount that is certainly one", () => {
  for (const [typed, minor] of [
    ["1250", 125_000],
    ["1,250.5", 125_050],
    ["1,00,000", 10_000_000],
    ["1 00 000.50", 10_000_050],
    ["₹ 499", 49_900],
  ] as const)
    expect(inr(typed), typed).toBe(minor);
  expect(parseMoney("$1,234.50", "USD")?.minor).toBe(123_450);
});

it("gives nothing rather than a guess", () => {
  for (const typed of [
    "",
    "12,50",
    "1,2,3",
    "$500",
    "12 15",
    "1.234,56",
    "10.505",
    "5 lakh",
    "1e5",
    "1,,000",
    ",500",
  ])
    expect(inr(typed), typed).toBeNull();
});

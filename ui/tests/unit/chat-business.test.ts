import { expect, it } from "vitest";
import type { Message } from "@/contracts";
import { offer, calculate, selectedPoster, posters } from "@/features/chat/business-data";

const input = { price: "1999.50", cost: "700", fixed: "4000", orders: "9", capacity: "6" };
it("charges and fulfils only to capacity, rounds the break-even price up to a whole minor unit", () => {
  expect(calculate(input, "INR").result).toMatchObject({
    filled: 6,
    revenue: 1199700,
    expenses: 820000,
    net: 379700,
    minimum: 4,
    coverPrice: 136667,
  });
  expect(calculate({ ...input, orders: "0" }, "INR").result).toMatchObject({
    filled: 0,
    coverPrice: null,
    net: -400000,
  });
  expect(calculate({ ...input, price: "0.40", cost: "0.10", fixed: "0.90" }, "INR").result).toMatchObject({
    minimum: 3,
  });
});
it("never coerces blank or fractional orders, excessive precision or unexpected data", () => {
  const raw = { title: "Class", currency: "INR", ...input };
  expect(offer(JSON.stringify(raw))?.inputs).toEqual(input);
  for (const change of [
    { currency: "XYZ" },
    { currency: "JPY" },
    { price: 0.001 },
    { orders: 2.5 },
    { cost: null },
    { orders: "" },
    { fixed: -1 },
    { capacity: 100000 },
    { price: "1e6" },
    { action: "bad" },
    { title: "a\nb" },
  ]) {
    expect(offer(JSON.stringify({ ...raw, ...change }))).toBeUndefined();
  }
  expect(calculate({ ...input, price: "700" }, "INR").result?.minimum).toBeNull();
  expect(calculate({ ...input, price: "500" }, "INR").result?.minimum).toBeNull();
});
it("requires the same completed reply and chosen words at the same position", () => {
  const source = JSON.stringify([{ headline: "One" }, { headline: "Two", subline: "For today" }]);
  const msg = (s: string) =>
    ({
      sender: { kind: "agent" },
      state: "complete",
      parts: [{ type: "text", text: "Summary\n\n~~~poster\n" + s + "\n~~~" }],
    }) as Message;
  const link = { source, line: 3, part: 0, index: 1 };
  expect(selectedPoster(msg(source), link)).toEqual({
    headline: "Two",
    subline: "For today",
    template: "orbit",
  });
  expect(selectedPoster(msg(source.replace("Two", "Three")), link)).toBeUndefined();
  expect(selectedPoster({ ...msg(source), state: "writing" }, link)).toBeUndefined();
  expect(selectedPoster(msg(source), { ...link, line: 1 })).toBeUndefined();
  expect(selectedPoster(msg(source), { ...link, index: 2 })).toBeUndefined();
  for (const bad of [
    [],
    [{ headline: "one", asset_id: "f" }],
    Array(4).fill({ headline: "one" }),
    [{ headline: "text\u202e" }],
    [{ headline: "a".repeat(97) }],
  ])
    expect(posters(JSON.stringify(bad))).toBeUndefined();
});

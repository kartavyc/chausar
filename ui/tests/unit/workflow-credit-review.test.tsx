import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Approval, Quote, WorkflowStepView } from "@/contracts";
import { yesLabel } from "@/features/approvals/card";
import { standing } from "@/features/approvals/summary";
import { creditKey, creditRequest, creditValue } from "@/features/workflow-media/credits";
import { changedQuote, estimate, orders } from "@/features/workflow-media/orders";
import { QuoteResult, recordedQuote } from "@/features/workflow-media/result";
import { prefs } from "@/kit/prefs";

const initial = prefs.get();
afterEach(() => prefs.set(initial));
const input = { kind: "voice", voice: "tea", prompt: "Tea for two" };
const quote: Quote = {
  provider: "elevenlabs",
  model: "eleven_flash_v2_5",
  paid: true,
  estimate: true,
  amount: { minor: 1, currency: "USD" },
  basis: "11 characters at $0.000040 each, from the provider's published prices (2026-12-16).",
};

it("keeps credit estimates with the matching workspace, content and price only", async () => {
  const request = { input, service: "ElevenLabs", ...quote };
  const same = creditRequest(request)!;
  const key = await creditKey("shop", same);
  expect(key).not.toContain(input.prompt);
  expect(await creditKey("garden", same)).not.toEqual(key);
  expect(creditRequest({ ...request, input: { ...input, confirm_cost: true, order_key: "order" } })).toBe(
    same,
  );
  for (const change of [
    { service: "Other" },
    { model: "new" },
    { basis: "Revised" },
    { amount: { currency: "INR", minor: 1 } },
    { amount: { currency: "USD", minor: 2 } },
    ...[
      { prompt: "Tea for one" },
      { voice: "new" },
      { seconds: 10 },
      { count: 2 },
      { aspect: "4:5" },
      { refs: ["tea"] },
    ].map((args) => ({ input: { ...input, ...args } })),
  ])
    expect(creditRequest({ ...request, ...change })).not.toBe(same);
  for (const change of [
    { prompt: "{{ trigger.words }}" },
    { refs: ["{{ trigger.photo }}"] },
    { seconds: "{{ trigger.duration }}" },
  ])
    expect(creditRequest({ ...request, input: { ...input, ...change } })).toBeUndefined();
  expect(creditValue("0.125")).toBe(true);
  for (const item of [null, "0", "0.000000", "001", "-3", "1e6", "1.1234567", "credits", 4, { credits: 2 }])
    expect(creditValue(item)).toBe(false);
});

it("a changed price is a new quote, never an order or a charge", () => {
  const after = {
    label: "After your yes",
    text: "Nothing is sent yet: the price is shown, and sending is asked again.",
  };
  const approval = {
    tool: "content.generate",
    effect: "spend",
    facts: { shown: [after] },
    state: "done",
    result: { needs_confirmation: true, quote },
  } as Approval;
  expect(yesLabel(approval)).toBe("Check the new price");
  expect(yesLabel({ ...approval, facts: { shown: [{ ...after, written: true }] } })).toBe("Approve order");
  expect(standing(approval, undefined)[1]).toBe("Price checked. No order placed.");
  const step = {
    kind: "media",
    state: "done",
    input: { tool: approval.tool, input },
    output: approval.result,
  } as WorkflowStepView;
  expect(recordedQuote(step)).toEqual(quote);
  expect(recordedQuote({ ...step, input: { tool: "content.generate_quote" }, output: quote })).toEqual(quote);
  const panel = () => renderToStaticMarkup(<QuoteResult step={step} />);
  expect(panel()).toContain("Estimated $0.01 USD");
  prefs.set({ ...initial, language: "hi" });
  expect(panel()).toContain("हर एक की कीमत $0.000040");
  expect(panel()).toContain("कोई ऑर्डर नहीं दिया गया");
  for (const change of [
    { pinned: true },
    { shortened: true },
    { preview: {} },
    { kind: "transform" },
    { input: { tool: "another.tool" } },
    { output: { quote, needs_confirmation: false } },
    { output: { quote: { ...quote, amount: { currency: "?", minor: 1 } }, needs_confirmation: true } },
  ])
    expect(recordedQuote({ ...step, ...change } as WorkflowStepView)).toBeUndefined();
});

it("excludes a replaced quote from the order subtotal while retaining its review", () => {
  const old = { ...quote, amount: { currency: "USD", minor: 40 } };
  const rows = orders(
    [quote, old, quote].map((expected_quote, i) => ({
      kind: "media",
      id: String(i),
      config: { tool: "content.generate", input: { ...input, expected_quote, confirm_cost: true } },
    })),
  );
  expect(estimate(rows, () => quote)).toEqual({
    totals: [{ currency: "USD", minor: 2 }],
    approvals: 3,
    unknown: 0,
  });
  for (const prior of [
    null,
    {},
    { ...old, model: "{{ trigger.model }}" },
    { ...old, amount: { currency: "USD", minor: "{{ trigger.price }}" } },
  ])
    expect(changedQuote({ expected_quote: prior }, quote)).toBe(false);
});

it("a quoted service can be free, unpriced or estimated without a charge or permission", () => {
  const step = {
    kind: "tool",
    state: "done",
    input: { tool: "content.generate_quote", input: { ...input, confirm_cost: true, expected_quote: quote } },
    output: quote,
  } as WorkflowStepView;
  const view = (changes: Partial<Quote>) =>
    renderToStaticMarkup(<QuoteResult step={{ ...step, output: { ...quote, ...changes } }} />);
  const unknown = view({ amount: null, basis: "The provider charges your account directly." });
  expect(unknown).toContain("Price not known");
  expect(unknown).toContain("No order placed");
  expect(unknown).not.toMatch(/charges your account|confirm_cost|Paid|Estimated|Free/);
  const free = view({ paid: false, estimate: false, amount: null, basis: "Free." });
  expect(free.match(/Free/g)).toHaveLength(1);
  expect(free).not.toMatch(/Estimated|Charged|credits/);
  expect(view({ amount: { currency: "INR", minor: 156 } })).toContain("Estimated ₹1.56 INR");
  expect(view({ amount: { currency: "USD", minor: -1 } })).toBe("");
  expect(view({ paid: false })).toBe("");
  expect(view({ provider: "" })).toBe("");
  expect(recordedQuote({ ...step, state: "failed" })).toBeUndefined();
  prefs.set({ ...initial, language: "hi" });
  expect(view({ amount: null })).toContain("कीमत पता नहीं");
});

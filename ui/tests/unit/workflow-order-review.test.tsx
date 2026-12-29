import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Quote, WorkflowNode } from "@/contracts";
import { decision, estimate, orderOf, orders } from "@/features/workflow-media/orders";
import { Summary } from "@/features/workflow-media/review";
import { prefs } from "@/kit/prefs";

const initial = prefs.get();
afterEach(() => prefs.set(initial));
const image = (id: string, confirm: unknown = true): WorkflowNode => ({
  id,
  kind: "media",
  config: { tool: "content.generate", input: { kind: "image", provider: "fal", confirm_cost: confirm } },
});
const quote = (minor: number, currency = "USD"): Quote => ({
  provider: "fal",
  model: "sample",
  basis: "local",
  paid: true,
  estimate: true,
  amount: { minor, currency },
});
const caption = (engine: string): WorkflowNode => ({
  id: engine,
  kind: "tool",
  config: { tool: "content.transcribe", input: { engine, confirm_cost: true } },
});
it("unwraps indirect operations, including the string booleans the workflow fits at run time", () => {
  const nested = { name: "content.generate", input: { kind: "image", confirm_cost: " true " } };
  const wrapped: WorkflowNode = {
    id: "a",
    kind: "tool",
    config: { tool: "tools.call", input: { name: "tools.call", input: nested } },
  };
  const tool = orderOf(wrapped);
  expect(tool).toEqual(nested);
  expect(decision(tool?.input)).toBe("approval");
  expect(decision({ confirm_cost: "false" })).toBe("quote");
  expect(decision({ confirm_cost: "{{ trigger.order }}" })).toBe("later");
  expect(decision("{{ trigger.settings }}")).toBe("later");
  expect(orderOf({ ...wrapped, kind: "transform" })).toBeUndefined();
  expect(
    orderOf({ ...wrapped, config: { tool: "tools.call", input: { name: "content.generate_quote" } } }),
  ).toBeUndefined();
});
it("separates confirmed estimates by currency, counts repeated quotes and excludes disabled, paused and free steps", () => {
  const rows = orders([
    image("a"),
    image("b"),
    image("c"),
    image("price", false),
    image("off", "false"),
    { ...image("paused"), paused: true },
    caption("local"),
    caption("openai"),
    image("later", "{{ trigger.check }}"),
    image("free"),
    image("unknown"),
  ]);
  const price = quote(7);
  const read = (id: string) =>
    id === "c"
      ? quote(51, "INR")
      : id === "free"
        ? { ...price, paid: false }
        : id === "unknown" || id === "openai"
          ? undefined
          : price;
  expect(estimate(rows, (row) => read(row.step.id))).toEqual({
    approvals: 6,
    unknown: 3,
    totals: [
      { currency: "USD", minor: 14 },
      { currency: "INR", minor: 51 },
    ],
  });
  const html = () =>
    renderToStaticMarkup(
      <Summary rows={rows} read={({ step }) => ({ data: read(step.id), error: null, refetch: () => {} })} />,
    );
  expect(html()).toContain("Known estimates only · $0.14 · ₹0.51");
  expect(html()).toContain("3 steps have no fixed cost yet.");
  expect(html()).not.toContain("Estimated total");
  prefs.set({ ...initial, language: "hi" });
  expect(html()).toContain("सिर्फ़ उपलब्ध अनुमानों का जोड़");
});
it("never turns unknown, failed or unsafe amounts into a zero bill", () => {
  const rows = orders([image("a"), image("b")]);
  expect(estimate(rows, () => undefined)).toEqual({ approvals: 2, unknown: 2, totals: [] });
  expect(estimate(rows, () => quote(Number.MAX_SAFE_INTEGER + 1)).totals).toEqual([]);
  const html = renderToStaticMarkup(
    <Summary rows={rows} read={() => ({ data: quote(7), error: null, refetch: () => {} })} />,
  );
  expect(html).toContain("Estimated total for one use each · $0.14");
  expect(html).not.toContain("Known estimates only");
});

it("resolves only plain paths in the reviewed settings, without changing the workflow", () => {
  const step: WorkflowNode = {
    id: "a",
    kind: "tool",
    config: {
      tool: "{{ settings.operation }}",
      input: {
        name: "{{ settings.media.tool }}",
        input: {
          kind: "image",
          provider: "{{ settings.provider }}",
          model: "{{ trigger.model }}",
          confirm_cost: "{{ settings.pay }}",
        },
      },
    },
  };
  const original = structuredClone(step);
  const values = {
    operation: "tools.call",
    media: { tool: "content.generate" },
    provider: "fal",
    pay: false,
  };
  expect(orderOf(step, values)).toEqual({
    name: "content.generate",
    input: { kind: "image", provider: "fal", model: "{{ trigger.model }}", confirm_cost: false },
  });
  expect(orderOf(step, { ...values, operation: "{{ trigger.operation }}" })).toBeUndefined();
  expect(step).toEqual(original);
});

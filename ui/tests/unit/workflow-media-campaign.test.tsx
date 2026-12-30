import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type {
  Generation,
  GenerationProvider,
  GenerationSpend,
  GenKind,
  Quote,
  WorkflowRunView,
  WorkflowStepView,
} from "@/contracts";
import { creditItems, CreditSummary, creditTotals } from "@/features/workflow-media/credit-review";
import { orders, estimate, type Order } from "@/features/workflow-media/orders";
import { pictureUnits, Summary } from "@/features/workflow-media/review";
import { mediaRequest } from "@/features/workflow-media/request";
import {
  MediaRetryNotice,
  OrderResult,
  orderReference,
  runOrders,
} from "@/features/workflow-media/run-orders";
import { prefs } from "@/kit/prefs";

const env = vi.hoisted(() => ({ owner: true, available: true, read: vi.fn(), mutate: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: env.read,
  useAction: () => ({ mutate: env.mutate }),
  useHas: () => env.available,
}));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => env.owner,
  useCan: () => () => true,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  env.read.mockReset();
  env.owner = env.available = true;
});

const providers = ["Kiln", "Reed"].map(
  (title) =>
    ({
      title,
      id: title.toLowerCase(),
      connected: true,
      paid: true,
      kinds: ["image", "voice", "video", "3d"],
    }) as GenerationProvider,
);
function quote(provider: string, minor?: number, currency = "USD"): Quote {
  return {
    provider,
    model: "tea",
    basis: "Fixture",
    paid: true,
    estimate: true,
    amount: minor === undefined ? null : { minor, currency },
  };
}
const media = (id: string, kind: GenKind, extra = {}) => ({
  id,
  kind: "media" as const,
  config: {
    tool: "content.generate",
    input: {
      kind,
      provider: kind === "voice" ? "reed" : "kiln",
      prompt: "Tea leaves",
      confirm_cost: true,
      ...extra,
    },
  },
});

it("adds exact credit notes per service and per order, independently of money and repeated lookups", () => {
  const rows = orders([
    media("a", "image", { count: 4 }),
    media("b", "image", { count: 4 }),
    media("read", "voice"),
    media("clip", "video"),
    media("pot", "3d"),
    media("dynamic", "image", { prompt: "{{ trigger.words }}" }),
    media("price", "image", { confirm_cost: false }),
    media("changed", "image", { expected_quote: quote("kiln", 43) }),
    { ...media("held", "image"), paused: true },
    media("free", "voice"),
    media("conditional", "video", { confirm_cost: "{{ trigger.yes }}" }),
  ]).map((row) => ({ ...row, request: mediaRequest(row.input, providers) }));
  const read = ({ step: { id } }: Order) => ({
    data:
      id === "free"
        ? { ...quote("reed"), paid: false }
        : id === "read"
          ? quote("reed", 8, "INR")
          : id === "pot"
            ? quote("kiln")
            : quote("kiln", 2),
    error: null,
    refetch: () => {},
  });
  const items = creditItems(rows, read);
  expect(pictureUnits(rows, (row) => read(row).data)).toBe(10);
  const summary = renderToStaticMarkup(
    <Summary
      rows={rows}
      read={read}
      report={{ limit: 8, ask_kinds: ["voice", "video"] } as GenerationSpend}
    />,
  );
  expect(summary).toContain("10 paid pictures and videos");
  expect(summary).toContain("This run allows 8");
  expect(summary).toContain("3 steps need owner approval");
  expect(summary).toContain("5 steps may need cost approval");
  expect(items[0]?.request).toBe(items[1]?.request);
  const notes = new Map([
    [items[0]!.request!, "999999999.999999"],
    [items[2]!.request!, "1"],
    [items[3]!.request!, "0.000002"],
    [items[4]!.request!, "0.1"],
  ]);
  expect(creditTotals(items, notes)).toEqual({
    totals: [
      { service: "Kiln", credits: "2000000000.1" },
      { service: "Reed", credits: "1" },
    ],
    unknown: 2,
  });
  const html = () => renderToStaticMarkup(<CreditSummary items={items} notes={notes} />);
  expect(html()).toContain("2 steps excluded");
  expect(html()).toContain("Reed · 1 credit");
  expect(html()).not.toMatch(/USD|INR|\$/);
  expect(estimate(rows, (row) => read(row).data)).toEqual({
    approvals: 8,
    unknown: 2,
    totals: [
      { currency: "USD", minor: 8 },
      { currency: "INR", minor: 8 },
    ],
  });
  prefs.set({ ...original, language: "hi" });
  expect(html()).toContain("2000000000.1 क्रेडिट");
  expect(html()).toContain("2 कदम नहीं जोड़े गए");
  notes.clear();
  expect(html()).toBe("");
});

const generation: Generation = {
  id: "gen_tea",
  kind: "3d",
  provider: "kiln",
  model: "mug",
  prompt: "A clay cup",
  quote: quote("kiln"),
  state: "queued",
  asset_ids: [],
  created_at: 1,
  updated_at: 1,
};
const saved = {
  run_id: "run",
  node_id: "cup",
  state: "done",
  kind: "media",
  input: { tool: "content.generate" },
  output: { needs_confirmation: false, generation },
} as WorkflowStepView;
const run: WorkflowRunView = {
  mode: "live",
  id: "run",
  root_run_id: "run",
  workspace_id: "shop",
  title: "Tea catalogue",
  state: "done",
  cause: { source: "manual", by: "owner" },
  input: {},
  options: {},
  rounds: {},
  receipts: [],
  children: [],
  waits: [],
  cost_micros: 0,
  created_at: 1,
  updated_at: 2,
  definition: { nodes: [media("cup", "3d"), media("reuse", "3d")] },
  steps: [saved, { ...saved, node_id: "reuse" }],
};

it("groups references to one order without mistaking trial results, shortened outputs or quotes for work", () => {
  expect(runOrders(run)).toEqual([{ order: { kind: "3d", id: "gen_tea" }, names: ["cup", "reuse"] }]);
  expect(runOrders({ ...run, mode: "dry" })).toEqual([]);
  for (const change of [
    { pinned: true },
    { preview: {} },
    { shortened: true },
    { state: "failed" },
    { kind: "transform" },
    { input: { tool: "content.generate_quote" } },
    { output: { needs_confirmation: true, generation } },
    { output: { needs_confirmation: false, generation: { ...generation, id: "wrong" } } },
    { output: { needs_confirmation: false, generation: { ...generation, kind: "other" } } },
  ])
    expect(orderReference({ ...saved, ...change } as WorkflowStepView)).toBeUndefined();
  expect(runOrders({ ...run, steps: [{ ...saved, run_id: "other" }] })).toEqual([]);
});

it("reads the saved order after restart and never treats a finished step as delivery or payment", () => {
  const html = (changes: Partial<Generation>, error?: unknown) => {
    env.read.mockReturnValue({ data: { ...generation, ...changes }, error });
    return renderToStaticMarkup(<OrderResult order={orderReference(saved)!} />);
  };
  expect(html({})).toContain("In line");
  const checking = html({ state: "paused", can_resume: true, provider_job_id: "cup-1" });
  expect(checking).toContain("Resume checks");
  expect(checking).toContain("cup-1");
  expect(checking).not.toContain("Open results");
  const uncertain = html({ state: "uncertain", asset_ids: ["old"], receipt_id: "receipt" });
  expect(uncertain).toContain("No charge recorded");
  expect(uncertain).toContain("Receipt");
  expect(uncertain).not.toMatch(/Resume checks|Open results|Charged/);
  const done = html({
    state: "done",
    asset_ids: ["cup"],
    charge: { source: "provider", amount: { currency: "INR", minor: 206 } },
  });
  expect(done).toContain("Open results");
  expect(done).toContain("Charged ₹2.06 INR");
  expect(done).not.toMatch(/No charge recorded|Record charge/);
  const corrected = html({
    state: "failed",
    charge: { source: "owner", amount: { currency: "USD", minor: 0 } },
  });
  expect(corrected).toContain("Recorded $0.00 USD");
  expect(corrected).not.toContain("Charged");
  for (const invalid of [{ kind: "image" as const }, { id: "gen_other" }])
    expect(html(invalid)).not.toContain("A clay cup");
  expect(html({}, { code: "denied", message: "No access" })).not.toContain("A clay cup");
  prefs.set({ ...original, language: "hi" });
  expect(html({ state: "uncertain" })).toContain("प्रदाता का बिल जाँचें");
  env.available = false;
  expect(html({})).not.toContain("A clay cup");
  env.owner = false;
  expect(html({})).toBe("");
  expect(
    env.read.mock.calls.every(([op, input]) => op === "content.generation_get" && input.id === "gen_tea"),
  ).toBe(true);
  expect(env.mutate).not.toHaveBeenCalled();
});

it("distinguishes continuing the run from a new attempt that can pay again", () => {
  const notice = (source: WorkflowRunView, separate = false) =>
    renderToStaticMarkup(<MediaRetryNotice run={source} separate={separate} />);
  expect(notice(run)).toContain("skips completed steps");
  expect(notice(run, true)).toContain("can place a new order");
  expect(notice({ ...run, mode: "dry" })).toBe("");
  expect(
    notice({
      ...run,
      definition: {
        nodes: [
          media("price", "image", { confirm_cost: false }),
          media("speech", "voice", { provider: "system_speech" }),
        ],
      },
    }),
  ).toBe("");
  prefs.set({ ...original, language: "hi" });
  expect(notice(run, true)).toContain("नया ऑर्डर");
});

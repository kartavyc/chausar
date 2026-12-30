import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Choice, Provider } from "@/contracts";
import { BackgroundReviewSettings } from "@/features/settings/experiments";
import { memoryReviewAiHi } from "@/features/settings/memory-review-ai-hi";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { world } = vi.hoisted(() => ({
  world: {
    saved: {} as Record<string, unknown>,
    /** The engine's answer about a separate AI. */
    reviewer: null as unknown,
    asked: [] as unknown[],
    sent: vi.fn(),
    picked: {} as Choice,
    offered: [] as string[],
    providers: [] as unknown[],
  },
}));

const own = { seen: "own", provider: "Desk", model: "large", remaining_percent: null };
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "garden" }),
  useHas: () => true,
  useAction: () => ({ isPending: false, mutate: (input: unknown) => world.sent(input) }),
  useOp: (op: string, input: { agent_id?: string; memory_ai?: Choice }) => {
    const data = () => {
      if (op === "providers.list") return world.providers;
      if (op === "providers.choices") return { default: null };
      if (!input.agent_id) return world.saved;
      world.asked.push(input);
      const memory_ai = { choice: null, needs_consent: false, selection: world.reviewer };
      return { ...world.saved, selection: own, ...(input.memory_ai && { memory_ai }) };
    };
    return { isSuccess: true, isFetching: false, data: data(), refetch: vi.fn() };
  },
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ team: [{ id: "mira", workspace_id: "garden", state: "active", name: "Mira" }] }),
}));
vi.mock("@/features/ai/model-pick", () => ({
  effortWords: {},
  ModelPick: ({ list, usual, onChange }: ModelPickProps) => {
    world.offered = [usual, ...list.map((p) => p.id)];
    return <button aria-label="pick" onClick={() => onChange(world.picked)} />;
  },
}));
type ModelPickProps = { list: Provider[]; usual: string; onChange: (v: Choice) => void };
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Select: ({
    label,
    onChange,
    options,
  }: {
    label: string;
    onChange: (id: string) => void;
    options: { value: string }[];
  }) =>
    label === "Compare models on this account only" ? (
      <button
        aria-label="scope"
        data-values={options.map((o) => o.value).join(",")}
        onClick={() => onChange("studio")}
      />
    ) : null,
  Input: () => null,
  Field: ({ children }: { children: React.ReactNode }) => <div>{children}</div>,
  Load: ({ query, children }: { query: { data: unknown }; children: (v: unknown) => React.ReactNode }) =>
    children(query.data),
  Checkbox: ({ checked, disabled, onChange, label }: BoxProps) => (
    <button
      aria-label={label}
      data-on={checked ? "yes" : "no"}
      data-off={disabled ? "yes" : "no"}
      onClick={() => onChange(!checked)}
    />
  ),
  Button: ({ children, onClick, disabled }: React.ComponentProps<"button">) => (
    <button aria-label={String(children)} data-off={disabled ? "yes" : "no"} onClick={onClick} />
  ),
}));
type BoxProps = { checked: boolean; disabled?: boolean; onChange: (on: boolean) => void; label: string };

const account = (id: string, changes = {}) => ({
  id,
  name: id,
  connected: true,
  state: "ready",
  answered_at: 1,
  models: [
    { id: "small", name: "Small" },
    { id: "large", name: "Large", is_default: true },
  ],
  ...changes,
});
const small: Choice = { provider_id: "studio", model: "small" };
const reviewer = { seen: "studio-1", provider: "Studio", model: "small", remaining_percent: null };
const base = {
  revision: "r1",
  agent_id: "mira",
  daily_limit: { minor: 50, currency: "USD" },
  counted_micros: 0,
  needs_consent: false,
  proactive_messages: false,
  reserve_percent: 0,
  suggest_in_chat: false,
  selection: own,
  memory_ai: { choice: null, needs_consent: false, selection: null },
};
const both = "I allow background reviews with the accounts and models shown and this budget.";
const one = "I allow background reviews with this account, model and budget.";
const allow = "Allow background reviews";

const language = prefs.get().language;
let host: ReturnType<Document["createElement"]>;
let root: Root;

beforeEach(() => {
  Object.assign(world, { saved: base, reviewer: null, asked: [], picked: small });
  world.providers = [
    account("desk"),
    account("studio", { name: "Studio" }),
    account("elsewhere", { works_here: false }),
    account("off", { connected: false }),
  ];
  world.sent.mockReset();
  const page = new Document();
  const view = Object.assign(new EventTarget(), { document: page, HTMLIFrameElement: class {} });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set({ ...prefs.get(), language });
  vi.unstubAllGlobals();
});

const show = () => act(async () => root.render(<BackgroundReviewSettings />));
const named = (label: string) => host.find((e) => e.getAttribute("aria-label") === label)[0];
const press = (label: string) => act(async () => void dispatch(host, named(label)!, "click", { button: 0 }));
const off = (label: string) => named(label)!.getAttribute("data-off") === "yes";
const on = (label: string) => named(label)!.getAttribute("data-on") === "yes";

it("keeps the agent's own AI unless the owner picks an account that works here", async () => {
  await show();
  expect(world.offered).toEqual(["Same as the review agent", "desk", "studio"]);
  expect(host.textContent).not.toContain("are sent to this account");
  await press(one);
  await press(allow);
  expect(world.asked.at(-1)).toEqual({ agent_id: "mira" });
  expect(world.sent.mock.calls[0]![0].enable).not.toHaveProperty("memory_ai");
});

it("asks again for the separate AI and sends exactly the one that was shown", async () => {
  world.reviewer = reviewer;
  await show();
  await press(one);
  expect(off(allow)).toBe(false);
  await press("pick");
  // The earlier agreement did not cover this account.
  expect(on(both)).toBe(false);
  expect(off(allow)).toBe(true);
  expect(world.asked.at(-1)).toEqual({ agent_id: "mira", memory_ai: small });
  expect(host.textContent).toContain("Memory reviews use Studio · small");
  expect(host.textContent).toContain("No other AI takes over.");
  await press(both);
  expect(off(allow)).toBe(false);
  // Its account changed while the settings were open.
  world.reviewer = { ...reviewer, seen: "studio-2" };
  await show();
  expect(on(both)).toBe(false);
  await press(both);
  await press(allow);
  expect(world.sent).toHaveBeenCalledTimes(1);
  expect(world.sent.mock.calls[0]![0]).toMatchObject({
    previous: "r1",
    enable: { agent_id: "mira", seen: "own", memory_ai: { choice: small, seen: "studio-2" } },
  });
});

it("writes out the model of an account picked without one", async () => {
  world.picked = { provider_id: "studio" };
  await show();
  await press("pick");
  expect(world.asked.at(-1)).toEqual({
    agent_id: "mira",
    memory_ai: { provider_id: "studio", model: "large" },
  });
});

it("cannot be agreed to when the engine does not accept the account or model", async () => {
  await show();
  await press("pick");
  expect(host.textContent).toContain("cannot do memory reviews here");
  expect(off(both)).toBe(true);
  expect(off(allow)).toBe(true);
});

it("says when only memory reviews are paused, in Hindi too", async () => {
  world.saved = { ...base, memory_ai: { choice: small, needs_consent: true, selection: null } };
  await show();
  expect(host.textContent).toContain("Memory reviews are paused.");
  expect(host.textContent).not.toContain("Reviews are paused.");
  await act(async () => prefs.set({ ...prefs.get(), language: "hi" }));
  await act(async () => root.render(<BackgroundReviewSettings key="hi" />));
  for (const words of [
    "Memory reviews are paused. Check their account and model, then agree again.",
    "AI for memory reviews",
    "Applies to automatic reviews only. A review you start in a chat uses the AI that chat used.",
  ] as const)
    expect(host.textContent).toContain(memoryReviewAiHi[words]);
  expect(world.offered[0]).toBe(memoryReviewAiHi["Same as the review agent"]);
});

it("is absent and never sent to an engine without it", async () => {
  const { memory_ai: _, ...older } = base;
  world.saved = older;
  await show();
  expect(named("pick")).toBeUndefined();
  await press(one);
  await press(allow);
  expect(world.asked).not.toContainEqual(expect.objectContaining({ memory_ai: expect.anything() }));
  expect(world.sent.mock.calls[0]![0].enable).not.toHaveProperty("memory_ai");
});

const automatic = "Choose a lower-cost model automatically";
const comparison = { provider_id: "studio", input_bytes: 16000, review_micros: 2000, agent_micros: 10000 };

it("requires a named scope and a priced preview, and renews consent after a change", async () => {
  world.saved = { ...base, memory_ai: { ...base.memory_ai, lower_cost: false } };
  await show();
  expect(on(automatic)).toBe(false);
  await press(one);
  await press(automatic);
  expect(off(allow)).toBe(true);
  expect(named("scope")?.getAttribute("data-values")).toBe("desk,studio");
  await press("scope");
  expect(world.asked.at(-1)).toEqual({
    agent_id: "mira",
    memory_ai: { provider_id: "studio" },
    lower_cost: true,
  });
  expect(host.textContent).toContain("No lower-cost model with a verified price");
  expect(host.textContent).toContain("it skips the review");
  expect(off(both)).toBe(true);
  world.reviewer = { ...reviewer, comparison };
  await show();
  expect(host.textContent).toContain("Studio · small");
  expect(host.textContent).toContain("16,000 bytes");
  expect(host.textContent).toContain("$0.002");
  await press(both);
  world.reviewer = { ...reviewer, model: "tiny", comparison, seen: "new" };
  await show();
  expect(off(allow)).toBe(true);
  await press(both);
  await press(allow);
  expect(world.sent.mock.calls[0]![0].enable.memory_ai).toEqual({
    choice: { provider_id: "studio" },
    seen: "new",
    lower_cost: true,
  });
});

it("restores the saved scope in Hindi and keeps the manual choice when leaving the preview", async () => {
  world.saved = { ...base, memory_ai: { ...base.memory_ai, lower_cost: false, choice: small } };
  world.reviewer = reviewer;
  await show();
  await press(automatic);
  await press(automatic);
  expect(world.asked.at(-1)).toEqual({ agent_id: "mira", memory_ai: small });
  world.saved = {
    ...base,
    revision: "r2",
    memory_ai: { ...base.memory_ai, lower_cost: true, choice: { provider_id: "studio" } },
  };
  world.reviewer = { ...reviewer, comparison };
  await act(async () => prefs.set({ ...prefs.get(), language: "hi" }));
  await show();
  expect(on(memoryReviewAiHi[automatic])).toBe(true);
  expect(host.textContent).toContain("Studio · small");
  expect(host.textContent).toContain("बाइट");
  expect(host.textContent).toContain("मिटाने से पहले");
});

it("disambiguates the reviewed account and refuses a stale preview", async () => {
  world.saved = {
    ...base,
    memory_ai: { ...base.memory_ai, lower_cost: true, choice: { provider_id: "studio" } },
  };
  world.providers.push(account("other", { name: "Studio", works_here: false }));
  world.reviewer = { ...reviewer, comparison };
  await show();
  expect(host.textContent).toContain("Studio · studio · small");
  await press(both);
  expect(off(allow)).toBe(false);
  world.providers = [account("studio", { name: "Changed" })];
  await show();
  expect(off(allow)).toBe(true);
  expect(host.textContent).not.toContain("Studio ·");
  world.reviewer = { ...reviewer, provider: "Changed", comparison: { ...comparison, provider_id: "other" } };
  await show();
  expect(off(allow)).toBe(true);
  world.providers = [account("studio", { name: "" })];
  world.reviewer = { ...reviewer, provider: "", comparison, seen: "blank" };
  await show();
  expect(host.textContent).toContain("studio · small");
  expect(on(both)).toBe(false);
});

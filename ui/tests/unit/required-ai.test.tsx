import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Choice, Conversation, Provider } from "@/contracts";
import { SharedAi, RequiredAi, namedModel, usableAi } from "@/features/agents/required-ai";
import { nextAi } from "@/features/ai/required";
import { ChatModel } from "@/features/chat/chat-model";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const { world } = vi.hoisted(() => ({
  world: {
    ops: new Set<string>(),
    owner: true,
    queries: new Map<string, unknown>(),
    sent: vi.fn(),
    picked: {} as Choice,
  },
}));

vi.mock("@/engine", () => ({
  useCall: () => vi.fn(),
  useHas: () => true,
  useHasAll: (ops: string[]) => ops.every((op) => world.ops.has(op)),
  useOperations: () => ({
    data: new Map([["conversations.choose_ai", { input_schema: { properties: {} } }]]),
  }),
  usePatch: () => () => {},
  useWorkspace: () => ({ id: "garden", name: "Garden" }),
  useAction: (op: string) => ({
    isPending: false,
    error: null,
    reset: () => {},
    mutate: (input: unknown) => world.sent(op, input),
  }),
  useOp: (op: string) => ({ data: world.queries.get(op), refetch: vi.fn() }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => world.owner, useMay: () => true }));
vi.mock("@/shell/router", () => ({
  Link: ({ to, children }: { to: string; children: React.ReactNode }) => <a href={to}>{children}</a>,
}));
vi.mock("@/features/ai/model-pick", () => ({
  effortWords: { low: "A little", high: "A lot" },
  ModelPick: ({ onChange }: { onChange: (v: Choice) => void }) => (
    <button aria-label="pick" onClick={() => onChange(world.picked)} />
  ),
}));
vi.mock("@/features/ai/installed-programs", () => ({
  InstalledPrograms: () => null,
  mightFindProgram: () => false,
}));
vi.mock("@/features/ai/check-program", () => ({ CheckProgram: () => null }));
vi.mock("@/features/ai/plan-choice", () => ({ PlanChoice: () => "Plan choice" }));
vi.mock("@/features/chat/chat-model-history", () => ({ ModelHistory: () => null }));
vi.mock("@/kit", () => ({
  store: () => ({}),
  useStore: () => ({}),
  Button: ({ children, onClick, disabled }: React.ComponentProps<"button">) => (
    <button aria-label={String(children)} data-off={disabled ? "yes" : "no"} onClick={onClick}>
      {children}
    </button>
  ),
  Dialog: ({ children, actions }: { children: React.ReactNode; actions: React.ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Section: ({ title, children }: { title: string; children: React.ReactNode }) => (
    <div>
      {title} {children}
    </div>
  ),
  ErrorNote: () => "Error",
  Spinner: () => "Loading",
  Waiting: () => "Loading",
  toast: vi.fn(),
}));

const account = (id: string, name: string, models: string[], changes: Partial<Provider> = {}) =>
  ({
    id,
    name,
    connected: true,
    state: "ready",
    works_here: true,
    answered_at: 1,
    models: models.map((m, i) => ({ id: m, name: m, is_default: i === 0, efforts: ["low", "high"] })),
    ...changes,
  }) as unknown as Provider;
const cedar = account("cedar", "Cedar", ["one", "two"]);
const willow = account("willow", "Willow", ["small", "large"]);
const rule: Choice = { provider_id: "willow", model: "large", effort: "low" };
const agent = { id: "sana", name: "Sana", provider_id: "cedar", model: "one", fallbacks: [willow] };
const sana = agent as unknown as Agent;

const language = prefs.get().language;
let host: ReturnType<Document["createElement"]>;
let root: Root;

beforeEach(() => {
  world.ops = new Set(["agents.required_ai", "agents.require_ai"]);
  world.owner = true;
  world.sent.mockReset();
  world.queries = new Map<string, unknown>([
    ["providers.list", [cedar, willow]],
    ["providers.choices", { default: { provider_id: "cedar", model: "two" } }],
    ["agents.required_ai", { choice: null }],
  ]);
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

const show = (node: React.ReactNode) => act(async () => root.render(node));
const named = (label: string) => host.find((e) => e.getAttribute("aria-label") === label)[0];
const press = (label: string) => act(async () => void dispatch(host, named(label)!, "click", { button: 0 }));
const open = () =>
  act(async () => void dispatch(host, host.find((e) => e.nodeName === "BUTTON")[0]!, "click", { button: 0 }));
const off = (label: string) => named(label)!.getAttribute("data-off") === "yes";

it("names the exact model the owner will hold everyone to before it can be saved", async () => {
  await show(<RequiredAi />);
  expect(host.textContent).toContain("Off. Each agent uses its own AI.");
  await open();
  expect(off("Use for every agent")).toBe(true);
  expect(host.textContent).toContain("Backups are not used.");
  world.picked = { provider_id: "cedar" };
  await press("pick");
  await press("Use for every agent");
  // The workspace's usual model of that account, written out.
  expect(world.sent.mock.calls).toEqual([
    ["agents.require_ai", { previous: null, choice: { provider_id: "cedar", model: "two" } }],
  ]);
});

it("lets the owner remove it even when its account is gone", async () => {
  world.queries.set("agents.required_ai", { choice: rule });
  world.queries.set("providers.list", [cedar]);
  await show(<RequiredAi />);
  await open();
  expect(host.textContent).toContain("That AI or model is unavailable.");
  expect(off("Use for every agent")).toBe(true);
  await press("Let each agent use its own AI");
  expect(world.sent.mock.calls).toEqual([["agents.require_ai", { previous: rule, choice: null }]]);
});

it("does not save over a change made in another window", async () => {
  await show(<RequiredAi />);
  await open();
  world.picked = { provider_id: "willow", model: "small" };
  await press("pick");
  expect(off("Use for every agent")).toBe(false);
  world.queries.set("agents.required_ai", { choice: rule });
  await show(<RequiredAi />);
  expect(host.textContent).toContain("The AI changed in another window.");
  expect(off("Use for every agent")).toBe(true);
  expect(named("Let each agent use its own AI")).toBeUndefined();
});

it("is absent on an engine without it", async () => {
  world.ops.delete("agents.require_ai");
  await show(<RequiredAi />);
  expect(host.textContent).toBe("");
});

it("accepts only a listed model and thinking level of an account that works here", () => {
  const list = [cedar, account("away", "Away", ["x"], { works_here: false })];
  expect(usableAi({ provider_id: "cedar", model: "one", effort: "low" }, list)).toBe(true);
  for (const bad of [
    {},
    { provider_id: "cedar" },
    { provider_id: "cedar", model: "unlisted" },
    { provider_id: "cedar", model: "one", effort: "max" as const },
    { provider_id: "away", model: "x" },
  ])
    expect(usableAi(bad, list)).toBe(false);
  expect(namedModel({ provider_id: "cedar" }, list, { provider_id: "willow", model: "large" }).model).toBe(
    "one",
  );
});

it("comes before a chat's choice, which comes before the agent's own", () => {
  const local = { provider_id: "cedar", model: "two" };
  expect(nextAi({ ...sana, required_ai: rule }, local)).toEqual(rule);
  expect(nextAi(sana, local)).toEqual(local);
  expect(nextAi(sana)).toMatchObject({ provider_id: "cedar", model: "one" });
});

const talk = (choice: Choice | null) =>
  ({
    id: "c",
    kind: "direct",
    state: "open",
    active: [],
    queued: 0,
    agent_ids: ["sana"],
    choice,
  }) as never as Conversation;

it("a chat shows the shared AI, keeps its own choice and offers no way around it", async () => {
  const held = { ...sana, required_ai: rule };
  await show(<ChatModel conversation={talk({ provider_id: "cedar", model: "two" })} team={[held]} />);
  expect(host.textContent).toContain("Willow · large");
  await open();
  expect(host.textContent).toContain("Same AI for every agent");
  expect(host.textContent).toContain("This chat’s own choice is kept");
  for (const gone of ["may use these backups", "Plan choice", "Cedar"])
    expect(host.textContent).not.toContain(gone);
  expect(named("pick")).toBeUndefined();
  expect(named("Use for this chat")).toBeUndefined();
});

it("a new chat can drop the choice that would stop it from being sent", async () => {
  const choose = vi.fn();
  const held = { ...sana, required_ai: rule };
  await show(<ChatModel team={[held]} choice={{ provider_id: "cedar" }} onChoose={choose} />);
  await open();
  await press("Use the shared AI");
  expect(choose.mock.calls).toEqual([[null]]);
});

it("without the rule a chat can still choose", async () => {
  await show(<ChatModel conversation={talk(null)} team={[sana]} />);
  expect(host.textContent).toContain("Cedar · one");
  await open();
  expect(named("pick")).toBeDefined();
});

it("reads in Hindi, and only the owner is sent to the setting", async () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  await show(<SharedAi title="AI" choice={rule} />);
  expect(host.textContent).toContain("मालिक ने इस कार्यस्थान के हर एजेंट के लिए एक ही AI चुना है।");
  expect(host.textContent).toContain("एजेंट वाले पेज पर बदलें");
  world.owner = false;
  await show(<SharedAi title="AI" choice={rule} />);
  expect(host.textContent).not.toContain("एजेंट वाले पेज पर बदलें");
  await show(<RequiredAi />);
  expect(host.textContent).toContain("बंद है। हर एजेंट अपना AI इस्तेमाल करता है।");
  await open();
  // Everything but names is translated.
  expect(host.textContent.replace(/Garden|AI/g, "")).not.toMatch(/[A-Za-z]{2}/);
});

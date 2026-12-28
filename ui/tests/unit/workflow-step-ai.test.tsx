import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { prefs } from "@/kit/prefs";
import type { Names } from "@/features/workflows/names";
import { type Def, type Step, configure } from "@/features/workflows/model";
import { StepAI, needsAIReview } from "@/features/workflows/step-ai";
import { ReadWorkflow } from "@/features/workflows/read-first";

const env = vi.hoisted(() => ({
  owner: true,
  read: vi.fn(),
  publish: vi.fn(),
  picks: [] as ((value: string) => void)[],
  confirm: undefined as undefined | (() => void),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: env.read,
  useAction: () => ({ mutate: env.publish }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => env.owner }));
vi.mock("@/features/ai/model-list", () => ({
  useModelList: (p?: { models: unknown[] }) => p?.models ?? [],
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Select: ({ onChange, value }: { onChange: (value: string) => void; value: string }) => {
    env.picks.push(onChange);
    return <span>{value}</span>;
  },
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
  Button: ({ children, onClick, kind }: { children: ReactNode; onClick?: () => void; kind?: string }) => {
    if (kind === "primary") env.confirm = onClick;
    return <button>{children}</button>;
  },
}));

const prefsBefore = prefs.get();
const pick = { provider_id: "studio", model: "notes", effort: "high" };
const provider = {
  id: pick.provider_id,
  name: "Studio",
  account: "Fictional",
  connected: true,
  answered_at: 1,
  state: "ready",
  models: [{ id: "notes", name: "Notebook", is_default: true, efforts: ["low", "high"] }, { id: "short" }],
};
const names = {
  team: [],
  palette: { kinds: [{ kind: "agent", schema: { properties: { step_ai: {} } } }] },
} as unknown as Names;
const step: Step = {
  id: "write",
  kind: "agent",
  title: "Write a report",
  config: { prompt: "Draft", step_ai: pick },
};
const def: Def = {
  nodes: [{ id: "clock", kind: "trigger", config: { on: "schedule" } }, step],
  edges: [{ from: "clock", to: "write" }],
};
function editor(current: Def = def, lookups = names) {
  env.picks.length = 0;
  env.read.mockReturnValue({ data: [provider] });
  let edited = current;
  const html = renderToStaticMarkup(
    <StepAI
      step={current.nodes[1]!}
      def={current}
      names={lookups}
      set={(change) => {
        edited = configure(edited, "write", change);
      }}
    />,
  );
  return { html, edited: () => edited };
}
afterEach(() => {
  env.owner = true;
  env.confirm = undefined;
  vi.clearAllMocks();
  prefs.set(prefsBefore);
});

it("changes only the selected step, resets effort with the model, and removes a pin explicitly", () => {
  const { html, edited } = editor();
  expect(html).toContain("AI for this step");
  expect(html).toContain("How much it thinks");
  expect(html).toContain("backup account");
  env.picks[2]!("low");
  expect(edited().nodes[1]!.config?.step_ai).toEqual({ ...pick, effort: "low" });
  env.picks[1]!("short");
  expect(edited().nodes[1]!.config?.step_ai).toEqual({ provider_id: "studio", model: "short" });
  env.picks[0]!("agent");
  expect(edited().nodes[1]!.config).toEqual({ prompt: "Draft" });
  expect(edited().nodes[0]).toEqual(def.nodes[0]);
  const follow = editor(edited());
  env.picks[0]!("studio");
  expect(follow.edited().nodes[1]!.config?.step_ai).toEqual({ provider_id: "studio", model: "notes" });
});

it("does not request accounts for other roles, old engines, chats or mixed starts", () => {
  const ordinary = configure(def, "write", { step_ai: undefined });
  const off = () =>
    expect(env.read).toHaveBeenLastCalledWith(
      "providers.list",
      {},
      expect.objectContaining({ enabled: false }),
    );
  env.owner = false;
  expect(editor().html).toBe("");
  off();
  env.owner = true;
  expect(editor(ordinary, { team: [] } as unknown as Names).html).toBe("");
  off();
  expect(editor(configure(ordinary, "write", { conversation_id: "other" })).html).toBe("");
  off();
  expect(
    editor({
      ...ordinary,
      nodes: [...ordinary.nodes, { id: "manual", kind: "trigger", config: { on: "manual" } }],
    }).html,
  ).toBe("");
  off();
  expect(editor(configure(def, "clock", { on: "manual" })).html).toContain("Follow the agent");
  off();
});

it("keeps retired and imported selections repairable in English and Hindi", () => {
  const retired = configure(def, "write", { step_ai: { ...pick, model: "retired" } });
  expect(editor(retired).html).toContain("This choice is unavailable");
  const empty = configure(def, "write", { step_ai: { provider_id: "", model: "" } });
  expect(editor(empty).html).toContain("Choose an AI for this step again");
  prefs.set({ ...prefsBefore, language: "hi" });
  expect(editor(empty).html).toContain("इस कदम के लिए AI फिर से चुनें");
  expect(editor().html).toContain("यह चुनाव सिर्फ़ इस कदम के लिए है");
});

it("publishes exactly the reviewed version and refuses a stale or unavailable choice", () => {
  const view = {
    id: "wfl_test",
    title: "Weekly",
    definition: def,
    hands: [],
    shown_version: 3,
    hash: "seen",
    step_ai_review: "reviewed-client",
    problems: [],
    reads: ["Every week"],
  };
  function review(expected: string, problems: unknown[] = []) {
    env.read.mockImplementation((op) => ({
      data: op === "workflows.get" ? { ...view, problems } : [provider],
    }));
    return renderToStaticMarkup(<ReadWorkflow id={view.id} expected={expected} onClose={vi.fn()} />);
  }
  expect(review("other")).toContain("Review it again");
  expect(env.confirm).toBeUndefined();
  expect(review("seen", [{ severity: "error", message: "Unavailable", fix: "Choose again" }])).toContain(
    "Choose again",
  );
  expect(env.confirm).toBeUndefined();
  const html = review("seen");
  expect(html).toContain("Studio · Fictional");
  expect(html).toContain("Notebook");
  expect(html).toContain("A lot");
  env.confirm?.();
  expect(env.publish).toHaveBeenCalledWith({
    id: view.id,
    version: 3,
    hash: "seen",
    read: true,
    step_ai_review: "reviewed-client",
  });
  expect(needsAIReview({ data: { kind: "workflow_ai_review" } })).toBe(true);
  expect(needsAIReview({ code: "conflict" })).toBe(false);
});

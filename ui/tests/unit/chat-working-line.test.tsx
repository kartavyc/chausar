import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ActiveRun, Conversation, RunSignal } from "@/contracts";
import { WorkingLine } from "@/features/chat/working-line";
import { prefs, TipProvider } from "@/kit";

const data = vi.hoisted(() => ({ detail: vi.fn(), allowed: true }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: () => ({ data: data.detail() }),
}));
vi.mock("@/features/agents/use-agents", () => ({ useWho: () => ({ byId: new Map() }) }));
vi.mock("@/shell/role", () => ({ useMay: () => data.allowed }));
vi.mock("@/features/chat/helpers", () => ({ useHelperGroups: () => undefined, waitingFor: () => "" }));

const running: ActiveRun = { id: "turn", state: "working", turn: 3, agent_id: "agent", waiting_for: [] };
const chat = { id: "room", workspace_id: "workspace", state: "open", active: [running] } as Conversation;
const record = {
  ...running,
  conversation_id: chat.id,
  workspace_id: chat.workspace_id,
  plan: [{ text: "Current task", state: "active" }],
};
const show = (signal?: Partial<RunSignal>, active = running) => {
  const steps = new Map<string, RunSignal>();
  if (signal)
    steps.set(running.id, { run_id: running.id, agent_id: running.agent_id, state: "working", ...signal });
  return renderToStaticMarkup(
    <TipProvider>
      <WorkingLine conversation={{ ...chat, active: [active] }} asleep={false} steps={steps} />
    </TipProvider>,
  );
};
const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  data.detail.mockReset();
  data.allowed = true;
});
it("stops the live marker when a finished run arrives before the conversation refresh", () => {
  for (const state of ["failed", "stopped", "done", "over_budget"] as const) {
    data.detail.mockReturnValue({ ...record, state });
    expect(show({ step: "Old task" })).toBe("");
    data.detail.mockReturnValue(undefined);
    expect(show({ state })).toBe("");
    expect(show(undefined, { ...running, state })).toBe("");
  }
});
it("accepts only a step from this agent and the matching conversation, workspace and turn", () => {
  data.detail.mockReturnValue(record);
  expect(show({ step: "Look up notes" })).toContain("Look up notes");
  expect(show({ step: "Wrong agent", agent_id: "other" })).toContain("Current task");
  expect(show({ step: "Wrong agent", agent_id: "other" })).not.toContain("Wrong agent");
  for (const changed of [
    { turn: 2 },
    { agent_id: "other" },
    { workspace_id: "other" },
    { conversation_id: "other" },
    { id: "other" },
  ]) {
    data.detail.mockReturnValue({ ...record, ...changed });
    expect(show()).not.toContain("Current task");
  }
  data.allowed = false;
  data.detail.mockReturnValue(record);
  expect(show()).not.toMatch(/Current task|See progress and steps/);
});
it.each([
  ["en", "Waiting for you"],
  ["hi", "आपकी राह देख रहा है"],
] as const)("shows a decision separately from work in %s", (language, label) => {
  prefs.set({ ...initial, language });
  data.detail.mockReturnValue({ ...record, state: "waiting", waiting: [{ kind: "approval" }] });
  const html = show({ step: "Earlier activity" }, { ...running, state: "waiting" });
  expect(html).toContain(label);
  expect(html).not.toMatch(/Earlier activity|Current task|spinner|logo-moves/);
});

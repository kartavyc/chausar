import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ActiveRun, Conversation, RunSignal } from "@/contracts";
import { WorkingLine } from "@/features/chat/working-line";
import { prefs, TipProvider } from "@/kit";

const data = vi.hoisted(() => ({ detail: vi.fn(), allowed: true, owner: true, online: true }));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  useNow: () => 100,
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: (op: string) => ({
    data: op === "providers.list" ? [{ id: "codex", connected: true }] : data.detail(),
  }),
  useStatus: () => ({ state: data.online ? "online" : "connecting" }),
  useHas: () => true,
  useSignal: () => {},
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({
    byId: new Map([
      ["second", { name: "Meera" }],
      ["held", { name: "Anita" }],
    ]),
  }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => data.allowed, useOwner: () => data.owner }));
vi.mock("@/features/chat/helpers", () => ({ useHelperGroups: () => undefined, waitingFor: () => "" }));

const running: ActiveRun = { id: "turn", state: "working", turn: 3, agent_id: "agent", waiting_for: [] };
const chat = {
  id: "room",
  workspace_id: "workspace",
  state: "open",
  agent_ids: ["agent"],
  active: [running],
} as Conversation;
const record = {
  ...running,
  conversation_id: chat.id,
  workspace_id: chat.workspace_id,
  choice: { provider_id: "codex" },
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
  data.owner = data.online = true;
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

const login = "The AI for this chat needs sign-in or an updated key.";
const limited = "Codex has reached its limit for now.";
function waiting(title: string, until?: number, key = "provider:codex", provider_id = "codex") {
  data.detail.mockReturnValue({
    ...record,
    choice: { provider_id },
    state: "waiting",
    waiting: [{ id: "hold", key, kind: "provider", title, until }],
  });
  return show(undefined, { ...running, state: "waiting", waiting_for: [title] });
}

it.each([
  [
    "en",
    "AI limit reached",
    "Review AI plan",
    "Ask the owner to check the AI plan.",
    "AI settings",
    "Update Claude Code",
  ],
  ["hi", "AI की सीमा पूरी", "AI प्लान देखें", "मालिक से AI प्लान जाँचने को कहें।", "AI सेटिंग", "Claude Code अपडेट करें"],
] as const)(
  "shows one actionable hold and keeps account controls owner-only in %s",
  (language, limit, review, owner, settings, update) => {
    prefs.set({ ...initial, language });
    expect(waiting(limited, 200)).toContain(limit);
    expect(waiting(limited, 200)).toContain(review);
    expect(waiting(login)).toContain(settings);
    expect(
      waiting("This version of Claude Code is too old for Chausar.", undefined, "provider:claude", "claude"),
    ).toContain(update);
    data.owner = false;
    expect(waiting(limited, 200)).toContain(owner);
    expect(waiting(limited, 200)).not.toContain(review);
    expect(waiting(login)).not.toContain(settings);
    expect(waiting(login)).not.toContain("/settings");
  },
);

it("keeps mismatched, default and untrusted wait keys away from a specific account", () => {
  for (const key of [
    "provider:other",
    "provider:default",
    "provider:https://untrusted.example",
    "agent:codex",
  ]) {
    const html = waiting(limited, 200, key);
    expect(html).not.toMatch(/Review AI plan|untrusted|provider:|Buy/);
  }
  expect(waiting("Service error https://untrusted.example", 200)).not.toContain("untrusted");
  data.online = false;
  expect(waiting(login)).toBe("");
  data.online = true;
  data.allowed = false;
  expect(waiting(login)).not.toMatch(/updated key|AI settings/);
});

it("does not turn a timed provider hold into a disconnected device or a login request", () => {
  const retry = waiting("The AI connection was interrupted. Chausar will try again automatically.", 200);
  expect(retry).toContain("will try again automatically");
  expect(retry).not.toMatch(/AI settings|offline|No update|sign-in/);
  const down = waiting("An AI is not answering right now. Trying again soon.", 200);
  expect(down).toContain("Trying again soon");
  expect(down).not.toMatch(/offline|No update|sign-in/);
  expect(
    waiting(
      "This computer is not connected to the internet, so a server could not be reached. Trying again soon.",
      200,
    ),
  ).toContain("Check the internet on the computer running Chausar");
});

it("lists each other active reply once, leaving separately verified provider holds to the queue", () => {
  const second = { ...running, id: "next", agent_id: "second" };
  const held: ActiveRun = {
    ...running,
    id: "login",
    agent_id: "held",
    state: "waiting",
    requested_by: { kind: "owner" },
    waiting_for: [login],
  };
  const render = (agent_id: string) =>
    renderToStaticMarkup(
      <TipProvider>
        <WorkingLine
          conversation={{ ...chat, active: [running, second, held] }}
          asleep={false}
          steps={
            new Map([[second.id, { run_id: second.id, agent_id, state: "working", step: "Count parcels" }]])
          }
        />
      </TipProvider>,
    );
  const html = render("second");
  expect(html).toContain("Other work in this chat (1)");
  expect(html).toContain("View progress for Meera");
  expect(html).toContain("Count parcels");
  expect(html).not.toMatch(/Anita|sign-in/);
  expect(render("someone-else")).not.toContain("Count parcels");
  data.allowed = false;
  expect(render("second")).not.toMatch(/Count parcels|View progress/);
});

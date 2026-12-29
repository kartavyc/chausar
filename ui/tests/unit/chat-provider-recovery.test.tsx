import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Conversation, Message, Provider, Run, Wait } from "@/contracts";
import type { Signal } from "@/engine";
import { ProviderRecovery } from "@/features/chat/provider-recovery";
import { providerIssue, providerStatus } from "@/features/chat/provider-status";
import { WorkingLine } from "@/features/chat/working-line";
import { prefs, TipProvider } from "@/kit";
import { Document, dispatch } from "./fake-dom";

const state = vi.hoisted(() => ({
  providers: [] as Provider[],
  owner: true,
  allowed: true,
  online: true,
  run: undefined as Run | undefined,
  chat: undefined as Conversation | undefined,
  signal: undefined as ((s: Signal) => void) | undefined,
  write: vi.fn(),
  refresh: vi.fn(),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useHas: (op: string) => op !== "providers.codex_program",
  useHasAll: () => false,
  useCall: () => state.write,
  useAction: () => ({ reset: () => {}, mutate: state.write, mutateAsync: state.write }),
  useCurrentServer: () => ({ id: "fixture", url: "http://127.0.0.1" }),
  useWorkspace: () => ({ id: "studio" }),
  useStatus: () => ({ state: state.online ? "online" : "connecting" }),
  useOp: (op: string) => ({
    data:
      op === "providers.list"
        ? state.providers
        : op === "runs.get"
          ? state.run
          : op === "conversations.get"
            ? state.chat
            : undefined,
    refetch: state.refresh,
  }),
  useOperations: () => ({ data: new Map([["conversations.choose_ai", {}]]) }),
  usePatch: () => state.write,
  useSignal: (_: string, f: (s: Signal) => void) => {
    state.signal = f;
  },
}));
vi.mock("@/shell/role", () => ({ useOwner: () => state.owner, useMay: () => state.allowed }));
vi.mock("@/features/agents/use-agents", () => ({ useWho: () => ({ byId: new Map([[agent.id, agent]]) }) }));
vi.mock("@/features/chat/helpers", () => ({ useHelperGroups: () => undefined, waitingFor: () => "" }));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children }: { children: ReactNode }) => <section>{children}</section>,
  Menu: () => null,
  Avatar: () => null,
}));

const agent = { id: "lead", name: "Asha", workspace_id: "studio", provider_id: "codex" } as Agent;
const active = { id: "run", agent_id: "lead", turn: 4, state: "working", waiting_for: [] } as const;
const chat: Conversation = {
  title: "Orders",
  pinned: false,
  preview: "",
  unread: 0,
  queued: 0,
  origin: "owner",
  created_at: 1,
  updated_at: 1,
  last_at: 1,
  id: "chat",
  workspace_id: "studio",
  state: "open",
  kind: "direct",
  agent_ids: ["lead"],
  active: [{ ...active, waiting_for: [] }],
};
const run = {
  ...active,
  workspace_id: "studio",
  conversation_id: chat.id,
  choice: { provider_id: "codex" },
  plan: [],
  waiting: [],
  updated_at: 1,
} as unknown as Run;
const writing: Message = {
  seq: 1,
  pinned: false,
  reactions: [],
  created_at: 1,
  id: "reply",
  run_id: run.id,
  workspace_id: "studio",
  conversation_id: chat.id,
  state: "writing",
  sender: { kind: "agent", agent_id: agent.id },
  parts: [],
  updated_at: 1,
};
const codex = (): Provider => ({
  id: "codex",
  name: "Codex",
  kind: "program",
  state: "ready",
  connected: true,
  custom: false,
  default: false,
  account: "Studio owner",
  answered_at: 1,
  checked_at: Date.now() - 5000,
  models: [],
  limits: [{ name: "Plan", used_percent: 100, resets_at: Date.now() + 600_000, credits_available: false }],
  continuity: { revision: "first", in_use: false, waiting: true, backup: false, expires_soon: false },
});

let dom: Document;
let root: Root;
let cache: QueryClient;
const initial = prefs.get();
const device = { onLine: true };
beforeEach(() => {
  state.owner = state.allowed = state.online = device.onLine = true;
  state.run = run;
  state.chat = undefined;
  state.providers = [
    { ...codex(), id: "other", name: "Another AI", account: "Wrong login", default: true },
    codex(),
  ];
  state.refresh.mockReset().mockResolvedValue({});
  state.write.mockReset();
  dom = new Document();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("navigator", device);
  vi.stubGlobal("document", dom);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { HTMLIFrameElement: class {}, clearTimeout, setTimeout }),
  );
  dom.defaultView = window;
  cache = new QueryClient();
  root = createRoot(dom.body as never);
});
afterEach(async () => {
  await act(async () => root.unmount());
  cache.clear();
  prefs.set(initial);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  expect(state.write).not.toHaveBeenCalled();
});
const show = (child: ReactNode) =>
  act(async () =>
    root.render(
      <QueryClientProvider client={cache}>
        <TipProvider>
          {child}
          <textarea defaultValue="कल की कीमत" />
        </TipProvider>
      </QueryClientProvider>,
    ),
  );
const click = async (label: string) => {
  await act(async () => {
    dispatch(dom.body, dom.body.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0]!, "click", {
      button: 0,
    });
  });
  await act(async () => vi.dynamicImportSettled());
};
const renderPlan = () =>
  show(<ProviderRecovery issue="limit" id="codex" chat={{ conversation: chat, team: [agent] }} />);

it("opens the exact account and its real plan controls in place without placing an order or changing AI", async () => {
  await renderPlan();
  const draft = dom.body.find((e) => e.tagName === "TEXTAREA")[0]!;
  const field = Object.assign(draft, { value: "कल की कीमत बदलें" });
  await click("Review AI plan");
  expect(state.refresh).toHaveBeenCalledOnce();
  expect(dom.body.textContent).toContain("Studio owner");
  expect(dom.body.textContent).toContain("no credits remain");
  expect(dom.body.textContent).toContain("Refresh limits");
  expect(dom.body.textContent).not.toMatch(/Wrong login|Buy credits/);
  await click("Use another AI");
  expect(dom.body.textContent).toContain("Anything running or queued keeps the current AI");
  expect(dom.body.find((e) => e.tagName === "TEXTAREA")[0]).toBe(draft);
  expect(field.value).toBe("कल की कीमत बदलें");
});
it("keeps the same account open when the last request settles but rejects a replaced login", async () => {
  const p = codex();
  const busy = {
    ...p,
    backup_revision: "ready",
    continuity: { ...p.continuity!, account_revision: "account-1", in_use: true },
  };
  state.providers = [busy];
  await renderPlan();
  await click("Review AI plan");
  const settled: Provider = {
    ...busy,
    state: "unhealthy",
    backup_revision: null,
    continuity: { ...busy.continuity, revision: "idle", in_use: false },
  };
  state.providers = [settled];
  await renderPlan();
  expect(dom.body.textContent).toContain("Studio owner");
  expect(dom.body.textContent).toContain("Use another AI");
  state.providers = [{ ...settled, continuity: { ...settled.continuity!, account_revision: "account-2" } }];
  await renderPlan();
  expect(dom.body.textContent).toContain("This connection changed");
  expect(dom.body.textContent).not.toMatch(/Studio owner|Use another AI/);
});
it("offers scheduling from an earlier credit error only while other work is active or queued", async () => {
  const reply = { id: "earlier", chat: chat.id, turn: run.turn };
  state.run = {
    ...run,
    id: reply.id,
    state: "failed",
    error: { code: "budget_exceeded", message: "", data: { provider: "codex" } },
  };
  const render = () => show(<ProviderRecovery issue="credit" id="codex" reply={reply} />);
  state.chat = { ...chat, active: [] };
  await render();
  await click("Review AI plan");
  expect(dom.body.textContent).not.toContain("Use another AI");
  state.chat = { ...chat, active: [{ ...chat.active[0]!, id: reply.id }] };
  await render();
  expect(dom.body.textContent).not.toContain("Use another AI");
  state.chat = { ...chat, queued: 0 };
  await render();
  expect(dom.body.find((e) => e.tagName === "BUTTON" && e.textContent === "Use another AI")).toHaveLength(1);
  await click("Use another AI");
  expect(dom.body.textContent).toContain("Choose next AI");
  expect(dom.body.textContent).not.toContain("Finish this reply");
});
it("withdraws an open review after the same provider ID changes account or access is lost", async () => {
  await renderPlan();
  await click("Review AI plan");
  const p = codex();
  state.providers = [{ ...p, continuity: { ...p.continuity!, revision: "replacement" } }];
  await renderPlan();
  expect(dom.body.textContent).toContain("This connection changed");
  expect(dom.body.textContent).not.toMatch(/Studio owner|Refresh limits|Use another AI/);
  state.owner = false;
  await renderPlan();
  expect(dom.body.textContent).toContain("Ask the owner");
  expect(dom.body.textContent).not.toContain("Review AI plan");
});
it("a stale reading is never a credit balance and a removed connection never falls back to another", async () => {
  state.providers[1]!.checked_at = 1;
  await renderPlan();
  await click("Review AI plan");
  expect(dom.body.textContent).not.toMatch(/no credits remain|may use your credits/i);
  state.providers.pop();
  await renderPlan();
  expect(dom.body.textContent).toContain("This connection changed");
  expect(dom.body.textContent).not.toContain("Wrong login");
});
it("keeps an interrupted reply distinct from a usage reset, even with overlapping agent waits", () => {
  const until = Date.UTC(2030, 3, 10);
  const wait: Wait = {
    id: "hold",
    kind: "provider",
    key: "provider:codex",
    title: "Codex has reached its limit for now.",
    until,
    created_at: 5,
  };
  const delay = {
    run_id: run.id,
    until,
    reset_at: until,
    because: "The AI has reached its limit. This work will continue automatically when the limit resets.",
  };
  expect(providerStatus(run, wait, [delay], 10).text).toContain("Work resumes after");
  for (const other of [{ run_id: "other" }, { until: until - 1 }, { reset_at: until + 1 }])
    expect(providerStatus(run, wait, [{ ...delay, ...other }], 10).text).not.toContain("Work resumes after");
  expect(providerStatus(run, wait, [delay], until).text).not.toContain("Work resumes after");
  const data = { provider: "codex", url: "https://outside.invalid", need: "update" };
  expect(providerIssue({ code: "uncertain", message: "", data })).toBeUndefined();
  expect(providerIssue({ code: "not_allowed_now", message: "", data })).toBe("update");
  expect(providerIssue({ code: "budget_exceeded", message: "", data })).toBe("credit");
  expect(providerIssue({ code: "budget_exceeded", message: "" })).toBeUndefined();
  expect(
    providerIssue({
      code: "budget_exceeded",
      message: "",
      data: { provider: "openrouter", reason: "openrouter_in_flight_budget" },
    }),
  ).toBeUndefined();
});

const showLine = (conversation = chat, message = writing) =>
  show(<WorkingLine conversation={conversation} asleep={false} steps={new Map()} messages={[message]} />);
const advance = (time: number) =>
  act(async () => {
    vi.advanceTimersByTime(time);
  });
const news = (kind: string, data: unknown, workspace_id = "studio") =>
  act(async () => {
    state.signal?.({ channel: chat.id, workspace_id, kind, data });
  });
it("observes silence only during this live turn and clears it on real progress", async () => {
  vi.useFakeTimers();
  await showLine();
  await advance(59_999);
  expect(dom.body.textContent).not.toContain("No update");
  await news("delta", { message_id: writing.id }, "other");
  await news("part", { message_id: "other" });
  await news("run", { run_id: "other", agent_id: agent.id });
  await advance(1);
  expect(dom.body.textContent).toContain("No update for a minute");
  expect(dom.body.textContent).not.toMatch(/offline|interrupted/);
  await news("delta", { message_id: writing.id });
  expect(dom.body.textContent).not.toContain("No update");
  await advance(50_000);
  await news("run", { run_id: run.id, agent_id: agent.id });
  await advance(20_000);
  expect(dom.body.textContent).not.toContain("No update");
  await showLine(chat, {
    ...writing,
    parts: [{ type: "tool", name: "files.list", state: "running", call: "a", title: "Reading" }],
  });
  await advance(90_000);
  expect(dom.body.textContent).not.toContain("No update");
  state.run = {
    ...run,
    state: "waiting",
    waiting: [{ id: "t", key: "t", kind: "time", title: "Later", created_at: 1 }],
  };
  await showLine({ ...chat, active: [{ ...chat.active[0]!, state: "waiting" }] });
  await advance(90_000);
  expect(dom.body.textContent).not.toContain("No update");
});

it("reports device connectivity independently of the local engine and leaves reconnection to the shell", async () => {
  prefs.set({ ...initial, language: "hi" });
  const idle = { ...chat, active: [] };
  await showLine(idle);
  expect(dom.body.textContent).not.toContain("ऑफ़लाइन");
  device.onLine = false;
  await act(async () => {
    window.dispatchEvent(new Event("offline"));
  });
  expect(dom.body.textContent).toContain("वाई-फ़ाई");
  state.online = false;
  await showLine();
  expect(dom.body.textContent).not.toContain("वाई-फ़ाई");
  state.online = true;
  device.onLine = true;
  await showLine(idle);
  expect(dom.body.textContent).not.toContain("ऑफ़लाइन");
});

it("shows only the sign-in or setup offered by the current program and rechecks permission", async () => {
  state.providers = [{ ...codex(), state: "needs_sign_in", fix: { kind: "sign_in", label: "Sign in" } }];
  await show(<ProviderRecovery issue="login" id="codex" />);
  await click("AI settings");
  expect(dom.body.textContent).toContain("Sign in");
  state.providers = [
    {
      ...codex(),
      id: "claude",
      name: "Claude Code",
      state: "unhealthy",
      limits: [],
      fix: { kind: "install", label: "Update Claude Code" },
    },
  ];
  await show(<ProviderRecovery issue="update" id="claude" />);
  await click("Check AI setup");
  expect(dom.body.textContent).toContain("Set up");
  state.allowed = false;
  await show(<ProviderRecovery issue="update" id="claude" />);
  expect(dom.body.textContent).not.toMatch(/Check AI setup|Set up|Studio owner/);
});

it("warns in Hindi about possible credit use and keeps a shared AI locked", async () => {
  prefs.set({ ...initial, language: "hi" });
  state.providers[1]!.limits[0]!.credits_available = true;
  await show(
    <ProviderRecovery
      issue="limit"
      id="codex"
      chat={{ conversation: chat, team: [{ ...agent, required_ai: { provider_id: "codex" } }] }}
    />,
  );
  await click("AI प्लान देखें");
  expect(dom.body.textContent).toContain("क्रेडिट इस्तेमाल हो सकते हैं");
  expect(dom.body.textContent).not.toMatch(/दूसरा AI लें|Buy/);
});

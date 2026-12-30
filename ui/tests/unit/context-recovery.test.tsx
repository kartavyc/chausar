import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import { ChatUsage, nearSummary } from "@/features/chat/usage";
import { prefs } from "@/kit";

const state = vi.hoisted(() => ({
  mayWrite: true,
  inspect: true,
  runChat: "design",
  context: {
    policy: { percent: 80, history_tokens: 36000, timing: "standard" },
    agents: [
      {
        agent_id: "lead",
        reported: true,
        window_tokens: 1000,
        used_tokens: 750,
        percent: 75 as number | null,
        compact_next: false,
      },
    ],
    can_compact: false,
    can_compact_now: false,
    summary_paused: false,
    idle_revision: "reviewed",
  },
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({}),
  useHas: () => true,
  useOp: (name: string) => ({
    data:
      name === "conversations.context"
        ? state.context
        : name === "runs.list"
          ? [
              {
                id: "run",
                workspace_id: "shop",
                conversation_id: state.runChat,
                state: "over_budget",
                turn: 1,
              },
            ]
          : [],
  }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["lead", { name: "Sam" }]]) }),
  Face: () => null,
}));
vi.mock("@/features/ai/chat-summary-settings", async (load) => ({
  ...(await load<typeof import("@/features/ai/chat-summary-settings")>()),
  ChatSummarySettings: () => null,
}));
vi.mock("@/shell/role", () => ({
  useMay: (name: string) => (name.startsWith("runs.") ? state.inspect : true),
  useOwner: () => true,
  useConversationAccess: () => () => state.mayWrite,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children }: { children: ReactNode }) => children,
  Load: ({ query, children }: { query: { data: unknown }; children: (data: unknown) => ReactNode }) =>
    children(query.data),
}));

const chat: Conversation = {
  id: "design",
  workspace_id: "shop",
  title: "Labels",
  kind: "direct",
  state: "open",
  agent_ids: ["lead"],
  pinned: false,
  preview: "",
  unread: 0,
  queued: 0,
  active: [],
  origin: "owner",
  last_at: 1,
  created_at: 1,
  updated_at: 1,
};
const render = () => renderToStaticMarkup(<ChatUsage chat={chat} close={() => {}} />);
const original = prefs.get();
const before = structuredClone(state);
afterEach(() => {
  Object.assign(state, structuredClone(before));
  prefs.set(original);
});

it("warns five points before each chosen timing, without inventing a percentage", () => {
  for (const threshold of [65, 80, 90]) {
    expect(nearSummary(threshold - 6, threshold)).toBe(false);
    expect(nearSummary(threshold - 5, threshold)).toBe(true);
    expect(nearSummary(threshold, threshold)).toBe(true);
  }
  expect(nearSummary(null, 80)).toBe(false);
  expect(nearSummary(90, undefined)).toBe(false);
  const row = state.context.agents[0]!;
  expect(render()).toContain("past 80%");
  row.compact_next = true;
  state.context.idle_revision = "";
  expect(render()).not.toContain("past 80%");
  expect(render()).not.toContain("Shorten after this reply");
  row.compact_next = false;
  row.reported = false;
  row.percent = null;
  expect(render()).not.toContain("% full");
  expect(render()).not.toContain("past 80%");
});

it.each([
  ["en", "Shorten after this reply", "AI credits", "Review limits", "A reply reached its limit"],
  ["hi", "इस जवाब के बाद इतिहास छोटा करें", "एआई क्रेडिट", "सीमाएँ देखें", "एक जवाब तय सीमा पर रुक गया है"],
] as const)(
  "offers only authorized recovery for a reply or a limit in %s",
  (language, shorten, cost, review, paused) => {
    prefs.set({ ...original, language });
    expect(render()).toContain(shorten);
    expect(render()).toContain(cost);
    state.mayWrite = false;
    expect(render()).not.toContain(shorten);
    state.mayWrite = true;
    state.context.idle_revision = "";
    state.context.summary_paused = true;
    expect(render()).toContain(paused);
    expect(render()).toContain(review);
    expect(render()).not.toContain(shorten);
    state.runChat = "unrelated";
    expect(render()).not.toContain(review);
    state.runChat = chat.id;
    state.inspect = false;
    expect(render()).not.toContain(review);
  },
);

it("marks the connection threshold and leaves the measured reading alone", () => {
  const row = state.context.agents[0]!;
  const policy = { percent: 65, history_tokens: 24000, timing: "earlier" };
  Object.assign(row, { provider_policy: policy });
  expect(render()).toContain("75% full");
  expect(render()).toContain("At the automatic summary threshold.");
  expect(render()).toContain("This account uses its own summary timing.");
  expect(render()).toContain("24,000 tokens");
  expect(render()).not.toContain("past 80%");
  row.percent = 62;
  expect(render()).toContain("past 65%");
  policy.percent = 90;
  expect(render()).not.toContain("past 65%");
  row.percent = null;
  expect(render()).not.toContain("% full");
});

it.each([
  ["en", "This uses no AI credits"],
  ["hi", "इसमें एआई क्रेडिट नहीं लगते"],
] as const)("explains local preparation only for an idle session at its limit in %s", (language, hint) => {
  prefs.set({ ...original, language });
  const row = state.context.agents[0]!;
  Object.assign(row, { session: true });
  expect(render()).not.toContain(hint);
  row.percent = 80;
  expect(render()).toContain(hint);
  row.compact_next = true;
  expect(render()).not.toContain(hint);
  row.compact_next = false;
  Object.assign(row, { session: false });
  expect(render()).not.toContain(hint);
});

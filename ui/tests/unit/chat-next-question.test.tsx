import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation, Message } from "@/contracts";
import type { DraftStore } from "@/features/chat/drafts";
import { NextQuestion } from "@/features/chat/next-question";
import { prefs, TipProvider } from "@/kit";

const state = vi.hoisted(() => ({
  owner: true,
  offer: { enabled: false, local_only: false } as { enabled: boolean; local_only?: boolean; text?: string },
  call: vi.fn(),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({ mutate: state.call }),
  useCall: () => state.call,
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "workspace" }),
  useHas: () => true,
  useHasAll: () => true,
  useOp: () => ({ data: {}, isSuccess: true }),
  opQuery: () => ({}),
}));
vi.mock("@tanstack/react-query", async (load) => ({
  ...(await load<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: state.offer }),
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/features/settings/experiments", () => ({ backgroundReviewOps: [] }));
vi.mock("@/features/chat/parts", () => ({ isReviewSuggestion: () => false }));
vi.mock("@/shell/role", () => ({ useOwner: () => state.owner }));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  state.owner = true;
  state.offer = { enabled: false, local_only: false };
  expect(state.call).not.toHaveBeenCalled();
});

function render() {
  const chat: Conversation = {
    id: "direct",
    title: "Delivery estimates",
    workspace_id: "workspace",
    origin: "owner",
    pinned: false,
    preview: "",
    unread: 0,
    created_at: 1,
    updated_at: 2,
    last_at: 2,
    kind: "direct",
    state: "open",
    agent_ids: ["agent"],
    active: [],
    queued: 0,
  };
  const messages = [
    {
      id: "question",
      sender: { kind: "owner" },
      state: "complete",
      parts: [{ type: "text", text: "How much?" }],
    },
    {
      id: "reply",
      sender: { kind: "agent", agent_id: "agent" },
      state: "complete",
      parts: [{ type: "text", text: "₹340" }],
      run_id: "run",
      provenance: { provider: "fixture" },
    },
  ] as Message[];
  return renderToStaticMarkup(
    <TipProvider>
      <NextQuestion
        chat={chat}
        messages={messages}
        source={{} as DraftStore}
        identity="fixture"
        input={{ current: null }}
      />
    </TipProvider>,
  );
}

it("separates local opt-in from the billable button and hides it on older engines", () => {
  expect(render()).toContain("without another AI request");
  expect(render()).toContain("One AI request may cost extra.");
  state.offer = { enabled: false };
  expect(render()).not.toContain("without another AI request");
});

it("shows the owner's local question without a paid request or review setup", () => {
  state.offer = { enabled: true, local_only: true, text: "What does ₹340 include?" };
  const html = render();
  expect(html).toContain("What does ₹340 include?");
  expect(html).toContain("Tab");
  expect(html).toContain('aria-checked="true"');
  expect(html).not.toContain("Suggest a follow-up");
  expect(html).not.toContain("Set up background reviews");
  state.owner = false;
  expect(render()).toBe("");
});

it("describes the local mode in Hindi", () => {
  prefs.set({ ...original, language: "hi" });
  expect(render()).toContain("एआई से दोबारा पूछे बिना");
});

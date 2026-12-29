import type { ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation, Message } from "@/contracts";
import type { DraftStore } from "@/features/chat/drafts";
import { NextQuestion } from "@/features/chat/next-question";
import { prefs, TipProvider } from "@/kit";

const state = vi.hoisted(() => ({
  owner: true,
  inspect: false,
  automatic: true,
  error: undefined as Error | undefined,
  offer: { enabled: false, local_only: false } as { enabled: boolean; local_only?: boolean; text?: string },
  call: vi.fn(),
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({ mutate: state.call }),
  useCall: () => state.call,
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "workspace" }),
  useHas: (op: string) => op !== "conversations.suggestion" || state.automatic,
  useHasAll: () => true,
  useOp: () => ({ data: {}, isSuccess: true }),
  opQuery: () => ({}),
}));
vi.mock("@tanstack/react-query", async (load) => ({
  ...(await load<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: state.offer, error: state.error }),
}));
// The real portal stays closed during server rendering. Inspect its children separately.
vi.mock("@/kit", async (load) => {
  const kit = await load<typeof import("@/kit")>();
  return {
    ...kit,
    Popover: (props: ComponentProps<typeof kit.Popover>) =>
      state.inspect ? props.children : <kit.Popover {...props} />,
  };
});
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@/features/settings/experiments", () => ({ backgroundReviewOps: [] }));
vi.mock("@/features/chat/parts", () => ({ isReviewSuggestion: () => false }));
vi.mock("@/shell/role", () => ({ useOwner: () => state.owner }));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  state.owner = true;
  state.inspect = false;
  state.automatic = true;
  state.error = undefined;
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

it("only shows the follow-up control at rest, without a checkbox or billing notice", () => {
  const html = render();
  expect(html).toContain('aria-label="Suggest a follow-up"');
  expect(html).toContain('aria-expanded="false"');
  expect(html).not.toMatch(/checkbox|cost extra|Ask AI once|without another AI request/);
});

it("separates local opt-in from the billable button and hides it on older engines", () => {
  state.inspect = true;
  expect(render()).toContain("without another AI request");
  expect(render()).toContain(
    "Use prices, times and comparisons in future replies without another AI request.",
  );
  expect(render()).toContain("Ask AI once");
  expect(render()).toContain("One AI request may cost extra.");
  state.offer = { enabled: false };
  expect(render()).not.toContain("without another AI request");
});

it("shows the owner's local question without a paid request or review setup", () => {
  state.offer = { enabled: true, local_only: true, text: "What does ₹340 include?" };
  const html = render();
  expect(html).toContain("What does ₹340 include?");
  expect(html).toContain("Tab");
  expect(html).toContain("Local suggestions on");
  expect(html).not.toContain("checkbox");
  state.inspect = true;
  const options = render();
  expect(options).toContain('checked=""');
  expect(options).not.toContain("Ask AI once");
  expect(options).not.toContain("Set up background reviews");
  state.owner = false;
  expect(render()).toBe("");
});

it("describes the local mode in Hindi", () => {
  prefs.set({ ...original, language: "hi" });
  state.inspect = true;
  expect(render()).toContain("एआई से दोबारा पूछे बिना");
  expect(render()).toContain("एआई से एक बार पूछें");
});

it("shows only the explicit, priced request when automatic suggestions are unsupported", () => {
  state.inspect = true;
  state.automatic = false;
  const html = render();
  expect(html).toContain("One AI request may cost extra.");
  expect(html).toContain("Ask AI once");
  expect(html).not.toContain("checkbox");
});

it("offers recovery instead of acting on stale suggestion settings", () => {
  state.error = new Error("Offline");
  state.offer = { enabled: true, local_only: true, text: "Stale question" };
  expect(render()).not.toContain("Stale question");
  state.inspect = true;
  const html = render();
  expect(html).toContain("Try again");
  expect(html).not.toMatch(/checkbox|Ask AI once|Stale question/);
});

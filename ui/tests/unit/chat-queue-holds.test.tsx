import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation, QueuedMessage, Run, Wait } from "@/contracts";
import { Queue } from "@/features/chat/queue";
import { prefs, TipProvider } from "@/kit";

const state = vi.hoisted(() => ({
  queue: [] as QueuedMessage[],
  runs: new Map<
    string,
    Pick<
      Run,
      | "id"
      | "conversation_id"
      | "kind"
      | "state"
      | "waiting"
      | "workspace_id"
      | "agent_id"
      | "turn"
      | "choice"
    >
  >(),
  owner: true,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  useNow: () => 100,
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({}),
  useCurrentServer: () => ({ id: "local" }),
  useWorkspace: () => ({ id: "studio" }),
  useHas: (op: string) => op === "providers.list" || op === "providers.connect",
  useEvents: () => {},
  usePatch: () => vi.fn(),
  useOp: (op: string, input: { id: string }) => ({
    data:
      op === "messages.queue"
        ? state.queue
        : op === "providers.list"
          ? [{ id: "selected-fixture" }]
          : state.runs.get(input.id),
  }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({
    self: state.owner ? "owner" : "member",
    mine: () => false,
    actor: () => "Fictional writer",
    byId: new Map([["lead", { name: "Anita" }]]),
  }),
}));
vi.mock("@/shell/role", () => ({
  useConversationAccess: () => () => state.owner,
  useOwner: () => state.owner,
  useMay: (op: string) => state.owner || op === "runs.get",
  useCan: () => (op: string) => state.owner || op === "runs.get",
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  state.queue = [];
  state.runs.clear();
  state.owner = true;
});

const signIn = "The AI for this chat needs sign-in or an updated key.";
const reconnect = "The AI connection was interrupted. Chausar will try again automatically.";

function render(waits: Wait[] = [], primary = false, turn = 1) {
  const chat: Conversation = {
    id: "proofs",
    workspace_id: "studio",
    title: "Proofs",
    kind: "direct",
    state: "open",
    agent_ids: ["lead"],
    pinned: false,
    preview: "",
    unread: 0,
    queued: state.queue.length,
    active: waits.length
      ? [
          {
            id: "run",
            agent_id: "lead",
            state: "waiting",
            turn: 1,
            requested_by: { kind: "owner" },
            waiting_for: waits.map((w) => w.title),
          },
        ]
      : [],
    origin: "owner",
    created_at: 1,
    updated_at: 1,
    last_at: 1,
  };
  if (waits.length && !primary)
    chat.active.unshift({ id: "main", agent_id: "other", state: "working", turn: 1, waiting_for: [] });
  if (waits.length) {
    state.runs.set("run", {
      id: "run",
      conversation_id: chat.id,
      workspace_id: chat.workspace_id,
      agent_id: "lead",
      turn,
      choice: {},
      state: "waiting",
      kind: "chat",
      waiting: waits,
    });
  }
  return renderToStaticMarkup(
    <TipProvider>
      <Queue chat={chat} enabled messages={[]} />
    </TipProvider>,
  );
}

const wait = (title: string, overrides: Partial<Wait> = {}): Wait => ({
  id: "hold",
  kind: "provider",
  title,
  key: "provider:selected-fixture",
  created_at: 1,
  ...overrides,
});

it.each([
  ["en", signIn, reconnect, "Waiting for other work in this channel to finish."],
  ["hi", "कुंजी अपडेट करें।", "चौसर अपने आप फिर कोशिश करेगा।", "दूसरे काम के पूरा होने का इंतज़ार है।"],
] as const)("distinguishes the server's holds in %s", (language, signInCopy, reconnectCopy, channelCopy) => {
  prefs.set({ ...original, language });
  const auth = render([wait(signIn)]);
  expect(auth).toContain(signInCopy);
  expect(auth).toContain('aria-haspopup="dialog"');
  expect(render([wait(signIn)], true)).toBe("");
  expect(auth).not.toContain(reconnectCopy);
  expect(auth).not.toContain(channelCopy);

  const retry = render([wait(reconnect, { until: 2 })]);
  expect(retry).toContain(reconnectCopy);
  expect(retry).not.toContain("/settings/ai");
  expect(retry).not.toContain(signInCopy);

  state.queue = [
    {
      id: "queued",
      sender: { kind: "person", device_id: "fixture" },
      conversation_id: "proofs",
      text: "Check the samples",
      files: [],
      skills: [],
      state: "waiting",
      reason: "channel_capacity",
      created_at: 1,
    },
  ];
  const busy = render();
  expect(busy).toContain(channelCopy);
  expect(busy).toContain("Fictional writer");
  expect(busy).toContain("Check the samples");
  expect(busy).not.toContain("/settings/ai");
  expect(busy).not.toContain(signInCopy);
});

it("keeps account details away from members and ignores unrelated or cleared waits", () => {
  state.owner = false;
  const member = render([wait(signIn)]);
  expect(member).toContain("Ask the owner to restore access");
  expect(member).not.toContain("selected-fixture");
  expect(member).not.toContain("/settings/ai");
  expect(render([wait(signIn, { kind: "owner" })])).not.toContain(signIn);
  expect(render([wait("The AI reached its limit.", { until: 2 })])).toBe("");
  expect(render()).toBe("");
});

it("names the held reply, shows its next check only while pending and rejects stale turns", () => {
  const later = wait(reconnect, { until: 20_000 });
  const html = render([later]);
  expect(html).toContain("View progress for Anita");
  expect(html).toContain("Next check at");
  expect(html).not.toMatch(/AI settings|Sign in|selected-fixture|restart/);
  expect(render([wait(reconnect, { until: 99 })])).not.toContain("Next check");
  expect(render([later], false, 2)).not.toContain("View progress");
  expect(render([wait(signIn, { until: 1000 })])).not.toContain("AI settings");
  expect(render([wait("private trace Trying again soon.", { until: 300 })])).not.toContain("private trace");
  const limited = render([wait("Sample has reached its limit for now.", { until: 300 })]);
  expect(limited).toContain("AI limit reached");
  expect(limited).not.toMatch(/Next check|Work resumes after|Sample/);
});

it.each(["en", "hi"] as const)("shows only the affected message's program hold in %s", (language) => {
  const hi = language === "hi";
  prefs.set({ ...original, language });
  const message: QueuedMessage = {
    id: "cups",
    sender: { kind: "owner" },
    conversation_id: "proofs",
    text: "Count cups",
    files: [],
    skills: [],
    state: "waiting",
    reason: "program_restart",
    created_at: 1,
  };
  state.queue = [message, { ...message, id: "plates", text: "Count plates", reason: "channel_capacity" }];
  const pending = render();
  const explanation = hi ? "चुनी हुई प्रति" : "restart with the selected copy";
  expect(pending.split(explanation)).toHaveLength(2);
  expect(pending).toContain(hi ? "दूसरे काम" : "other work in this channel");
  expect(pending).not.toMatch(/Codex|program_restart|selected-fixture/);
  state.queue = [{ ...message, reason: "program_review" }];
  expect(render()).toContain(hi ? "चुना हुआ प्रोग्राम जाँचना" : "check the selected program");
  state.queue = [{ ...message, state: "after_stop" }];
  expect(render()).not.toContain(explanation);
});

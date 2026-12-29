import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Agent, Conversation, QueueState } from "@/contracts";
import { Queue } from "@/features/chat/queue";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { prefs, TipProvider } from "@/kit";

const team = vi.hoisted(() => new Map<string, Partial<Agent>>());
const row = vi.hoisted(() => ({
  id: "message",
  conversation_id: "proofs",
  text: "Proof",
  reason: "",
  skills: [],
  files: [],
  state: "held" as QueueState,
  sender: { kind: "owner" },
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({}),
  useCurrentServer: () => ({ id: "local" }),
  useWorkspace: () => ({ id: "studio" }),
  useHas: () => false,
  useEvents: () => {},
  usePatch: () => vi.fn(),
  useOp: () => ({ data: [row] }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({ self: "owner", byId: team, mine: () => true, actor: () => "Me" }),
}));
vi.mock("@/shell/role", () => ({
  useCan: () => () => true,
  useConversationAccess: (chat: Conversation) => () => chat.agent_access !== "view",
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  team.clear();
});

function render(
  state: QueueState,
  reason = "",
  access?: "view" | "chat",
  scheduled = false,
  overrides: Partial<Conversation> = {},
) {
  row.state = state;
  row.reason = reason;
  const chat: Conversation = {
    id: "proofs",
    workspace_id: "studio",
    title: "Proofs",
    kind: "direct",
    state: access ? "open" : "paused",
    agent_access: access,
    next_ai: scheduled ? { choice: { provider_id: "fixture-private" } } : null,
    agent_ids: ["lead"],
    pinned: false,
    preview: "",
    unread: 0,
    queued: 1,
    active: access ? [{ id: "run", agent_id: "lead", turn: 1, state: "working", waiting_for: [] }] : [],
    origin: "owner",
    created_at: 1,
    updated_at: 1,
    last_at: 1,
    ...overrides,
  };
  return renderToStaticMarkup(
    <TipProvider>
      <Queue chat={chat} enabled messages={[]} />
    </TipProvider>,
  );
}

it.each([
  ["en", "Continue editing", "another device", "Wait for the edit to finish"],
  ["hi", "बदलाव जारी रखें", "दूसरे डिवाइस", "बदलाव पूरे होने दें"],
] as const)(
  "explains a protected edit in %s and permits removal after editing",
  (language, resume, warning, recovery) => {
    prefs.set({ ...original, language });
    const label = t("Take it back");
    const button = (html: string) => html.match(new RegExp(`<button[^>]*aria-label="${label}"[^>]*>`))?.[0];
    const held = render("held");
    expect(button(held)).toContain(' disabled=""');
    const notice = button(held)?.match(/aria-describedby="([^"]+)"/)?.[1];
    expect(held).toContain(`id="${notice}" role="status"`);
    expect(held).toContain(warning);
    expect(held).toContain(resume);
    expect(said("This message is being edited. Wait for the edit to finish before removing it.")).toContain(
      recovery,
    );
    for (const state of ["waiting", "after_stop"] as const) {
      const html = render(state);
      expect(button(html)).toBeDefined();
      expect(button(html)).not.toContain(' disabled=""');
      expect(html).not.toContain(warning);
    }
  },
);

it.each([
  ["en", "Waiting for confirmation", "did not confirm", "before the AI read", "separate reply"],
  ["hi", "पुष्टि का इंतज़ार", "पुष्टि नहीं की", "संदेश पढ़ने से पहले", "अलग जवाब"],
] as const)(
  "keeps a correction locked only while awaiting its receipt in %s",
  (language, pending, failed, missed, next) => {
    prefs.set({ ...original, language });
    const offered = render("after_stop", "steer_pending");
    expect(offered).toContain(pending);
    expect(offered).not.toContain("<button");
    for (const [reason, explanation] of [
      ["steer_unconfirmed", failed],
      ["steer_missed", missed],
    ] as const) {
      const html = render("after_stop", reason);
      expect(html).toContain(explanation);
      expect(html).not.toContain(t("Held after Stop"));
      for (const action of ["Change", "Send again", "Take it back"]) expect(html).toContain(t(action));
    }
    expect(render("waiting", "steer_next")).toContain(next);
  },
);

it("shows the same queue reason when access drops to view and removes every write control", () => {
  const reason = "You asked for it to wait.";
  expect(render("waiting", reason, "chat")).toContain("Stop and send");
  const view = render("waiting", reason, "view");
  expect(view).toContain(reason);
  expect(view).not.toContain("<button");
});

it("explains only an actual scheduled AI change and never exposes the provider identifier", () => {
  expect(render("waiting", "", "chat")).not.toContain("keep the current AI");
  const scheduled = render("waiting", "", "chat", true);
  expect(scheduled).toContain("keep the current AI");
  expect(scheduled).not.toMatch(/fixture-private|restart/);
});

it.each([
  ["en", "starting a new AI session", "chat’s own AI change"],
  ["hi", "AI का नया सत्र", "अलग से चुना गया AI"],
] as const)(
  "shows the agent’s pending session separately from queued delivery in %s",
  (language, notice, separate) => {
    prefs.set({ ...original, language });
    const agent = {
      id: "lead",
      name: "Anita",
      workspace_id: "studio",
      state: "active" as const,
      next_ai: { provider_id: "private-account", model: "private-model" },
    };
    team.set("lead", agent);
    const waiting = (changes: Partial<Conversation> = {}) =>
      render("waiting", "You asked for it to wait.", "chat", false, changes);
    const html = waiting();
    expect(html).toContain(notice);
    expect(html).toContain(t("You asked for it to wait."));
    expect(html).not.toMatch(/private-account|private-model/);
    expect(waiting({ kind: "side" })).toContain(notice);
    expect(render("waiting", "", "view")).not.toContain(notice);
    const checking = { id: "run", agent_id: "lead", state: "checking" as const, turn: 1, waiting_for: [] };
    expect(waiting({ active: [checking] })).toContain(notice);
    expect(render("waiting", "", "chat", true)).toContain(separate);
    for (const changes of [
      { choice: { provider_id: "own" } },
      { kind: "group" },
      { channel_id: "other" },
      { workspace_id: "other" },
      { active: [] },
      { active: [checking, { ...checking, id: "paused", state: "waiting" }] },
      { active: [{ id: "other", agent_id: "other", state: "working", turn: 1, waiting_for: [] }] },
    ] satisfies Partial<Conversation>[])
      expect(waiting(changes)).not.toContain(notice);
    expect(render("held", "", "chat")).not.toContain(notice);
    expect(render("after_stop", "", "chat")).not.toContain(notice);
    team.set("lead", { ...agent, required_ai: { provider_id: "shared" } });
    expect(waiting()).not.toContain(notice);
    team.set("lead", { ...agent, next_ai: null });
    expect(waiting()).not.toContain(notice);
  },
);

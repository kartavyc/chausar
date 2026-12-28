import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation, QueueState } from "@/contracts";
import { Queue } from "@/features/chat/queue";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { prefs, TipProvider } from "@/kit";

const row = vi.hoisted(() => ({
  id: "message",
  text: "Proof",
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
  usePatch: () => vi.fn(),
  useOp: () => ({ data: [row] }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({ self: "owner", mine: () => true, actor: () => "Me" }),
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => true }));

const original = prefs.get();
afterEach(() => prefs.set(original));

function render(state: QueueState) {
  row.state = state;
  const chat: Conversation = {
    id: "proofs",
    workspace_id: "studio",
    title: "Proofs",
    kind: "direct",
    state: "paused",
    agent_ids: ["lead"],
    pinned: false,
    preview: "",
    unread: 0,
    queued: 1,
    active: [],
    origin: "owner",
    created_at: 1,
    updated_at: 1,
    last_at: 1,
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

import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { BackgroundReviewSettings } from "@/features/settings/experiments";
import { Parts } from "@/features/chat/parts";

const hooks = vi.hoisted(() => ({
  saved: vi.fn(),
  candidate: vi.fn(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "workshop" }),
  useOp: (_op: string, input: { agent_id?: string }) => ({
    isSuccess: true,
    isFetching: false,
    data: input.agent_id ? hooks.candidate() : hooks.saved(),
    refetch: vi.fn(),
  }),
  useAction: () => ({ mutate: vi.fn() }),
}));
vi.mock("@/features/agents/use-agents", async (original) => ({
  ...(await original<typeof import("@/features/agents/use-agents")>()),
  useAgents: () => ({
    team: [{ id: "agent", workspace_id: "workshop", state: "active", name: "Workshop agent" }],
  }),
}));

const account = { seen: "review-account", provider: "Workshop plan", model: "Workshop model" };
const saved = {
  revision: "revision",
  agent_id: "agent",
  daily_limit: { minor: 50, currency: "USD" },
  counted_micros: 0,
  needs_consent: false,
  proactive_messages: true,
  selection: account,
};

it("shows an independent chat opt-in and reports known or unknown plan capacity", () => {
  hooks.saved.mockReturnValue({ ...saved, reserve_percent: 20, suggest_in_chat: false });
  hooks.candidate.mockReturnValue({ selection: { ...account, remaining_percent: 24 } });
  const known = renderToStaticMarkup(<BackgroundReviewSettings />);
  expect(known).toContain("Plan capacity to keep free");
  expect(known).toContain("24% remaining");
  expect(known).toContain("Daily spending cap in US dollars");
  expect(known).toContain("Send me an in-app notice");
  expect(known).toContain("Post review suggestions as agent messages");
  expect(known.match(/aria-checked="true"/g)).toHaveLength(1);

  hooks.candidate.mockReturnValue({ selection: { ...account, remaining_percent: null } });
  expect(renderToStaticMarkup(<BackgroundReviewSettings />)).toContain(
    "Current plan usage is unavailable for this account.",
  );
});

it("clears delivery consent for a changed account and supports an older engine", () => {
  hooks.saved.mockReturnValue({ ...saved, reserve_percent: 20, suggest_in_chat: true });
  hooks.candidate.mockReturnValue({ selection: { ...account, seen: "replacement", remaining_percent: 80 } });
  expect(renderToStaticMarkup(<BackgroundReviewSettings />)).not.toContain('aria-checked="true"');

  hooks.saved.mockReturnValue(saved);
  hooks.candidate.mockReturnValue({ selection: account });
  const legacy = renderToStaticMarkup(<BackgroundReviewSettings />);
  expect(legacy).toContain("Daily spending cap in US dollars");
  expect(legacy).not.toContain("Plan capacity to keep free");
  expect(legacy).not.toContain("Post review suggestions as agent messages");
});

it("renders the reviewer message as a labelled plain-text suggestion", () => {
  const html = renderToStaticMarkup(
    <Parts
      visual
      parts={[
        { type: "automated_update", sender_name: "Follow-up suggestion", text: "**Compare the boxes?**" },
      ]}
    />,
  );
  expect(html).toContain("Follow-up suggestion");
  expect(html).toContain("**Compare the boxes?**");
  expect(html).not.toContain("<button");
});

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Thread } from "@/contracts";
import { Assign } from "@/features/inbox/people";
import { prefs } from "@/kit/prefs";

vi.mock("@/engine", () => ({ useAction: () => ({ isPending: false }) }));
vi.mock("@/shell/role", () => ({ useMay: () => true }));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => {
    const agent = { id: "agt_desk", name: "Asha", state: "active" };
    return { team: [agent], byId: new Map([[agent.id, agent]]) };
  },
}));

const original = prefs.get();
afterEach(() => prefs.set(original));

function show(review?: boolean, changes: Partial<Thread> = {}) {
  const thread = { id: "thr_test", channel: "slack", assigned_agent: "agt_desk", ...changes } as Thread;
  return renderToStaticMarkup(<Assign thread={thread} revision="reviewed" slackReview={review} />);
}

it("only offers Slack review for a current assignment and an explicit engine setting", () => {
  expect(show()).not.toContain('role="switch"');
  expect(show(true, { channel: "telegram" })).not.toContain('role="switch"');
  expect(show(true, { assigned_agent: null })).not.toContain('role="switch"');
  expect(show(false)).toContain('aria-checked="false"');
  expect(show(true)).toContain('aria-checked="true"');
});

it("explains which messages may start a workflow and who prepares a reply", () => {
  for (const [language, direct, group] of [
    ["en", "direct messages and channels", "without sending it"],
    ["hi", "सीधे संदेशों और चैनल", "बिना भेजे जवाब"],
  ] as const) {
    prefs.set({ ...original, language });
    expect(show(false)).toContain(direct);
    expect(show(false)).toContain(
      language === "en" ? "11 earlier messages in this direct conversation" : "इसी निजी बातचीत",
    );
    expect(show(true, { group_chat: true })).toContain(
      language === "en" ? "11 earlier messages in this thread" : "11 पुराने संदेश",
    );
    expect(show(true, { group_chat: true })).toContain(group);
  }
});

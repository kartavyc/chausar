import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Thread } from "@/contracts";
import { Assign } from "@/features/inbox/people";
import { prefs } from "@/kit/prefs";

const access = vi.hoisted(() => ({ host_owner: true }));
vi.mock("@/engine", () => ({
  useAction: () => ({ isPending: false }),
  useWorkspace: () => ({ id: "shop" }),
  useStatus: () => ({ state: "online" }),
  useHasAll: () => true,
  useOp: () => ({ data: access }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => true }));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => {
    const agent = { id: "agt_desk", name: "Asha", state: "active" };
    return { team: [agent], byId: new Map([[agent.id, agent]]) };
  },
}));

const original = prefs.get();
afterEach(() => {
  access.host_owner = true;
  prefs.set(original);
});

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

it("points the local owner to team notes from supported conversations in both languages", () => {
  for (const [language, link] of [
    ["en", "Link messaging apps"],
    ["hi", "मैसेजिंग ऐप जोड़ें"],
  ] as const) {
    prefs.set({ ...original, language });
    access.host_owner = true;
    expect(show(true)).toContain(link);
    expect(show(true, { channel: "discord" })).toContain(link);
    expect(show(true, { channel: "telegram", group_chat: true })).toContain(link);
    expect(show(true, { channel: "telegram", group_chat: false })).not.toContain(link);
    access.host_owner = false;
    expect(show(true)).not.toContain(link);
  }
});

it("opens account notes only for supported Inbox reviews with a connection", () => {
  prefs.set({ ...original, language: "en" });
  const account = { connection_id: "shop-account" };
  expect(show(true)).not.toContain("Shared business notes");
  expect(show(true, account)).toContain("Shared business notes");
  expect(show(true, { ...account, channel: "discord" })).toContain("Shared business notes");
  expect(show(true, { ...account, channel: "telegram", group_chat: true })).toContain(
    "Shared business notes",
  );
  for (const channel of ["telegram", "mail"]) {
    expect(show(true, { ...account, channel, group_chat: false })).not.toContain("Shared business notes");
  }
  access.host_owner = false;
  expect(show(true, account)).not.toContain("Shared business notes");
});

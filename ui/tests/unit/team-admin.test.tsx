import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AdminDecision } from "@/features/settings/team-admin";
import { HistoryEntries, historyKinds } from "@/features/settings/access-history";
import { TeamAgentImpact } from "@/features/settings/team-agent-limits";
import { settingsPages } from "@/features/settings/sections";
import { prefs } from "@/kit/prefs";

vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
afterEach(() => prefs.set(original));
const current = {
  member: "Lee",
  teammate: "Uma",
  device_id: "dev_111111",
  device_name: "Shop",
  created_at: 1,
};
const choice = {
  member: "Uma",
  teammate: "Lee",
  device_id: "dev_222222",
  device_name: "Shop",
  created_at: 2,
};

describe.each([
  [
    "en",
    "loses admin access",
    "gets team admin access",
    "private chats",
    "Team admin access ended",
    "Only the owner can raise",
    "Open connections",
  ],
  [
    "hi",
    "एडमिन की पहुँच हट जाएगी",
    "टीम एडमिन की पहुँच मिलेगी",
    "निजी चैट",
    "टीम एडमिन की पहुँच खत्म हुई",
    "सिर्फ़ मालिक सीमाएँ बढ़ा",
    "खुले कनेक्शन",
  ],
] as const)("team admin in %s", (language, loses, gains, privacy, ended, ceiling, live) => {
  it("distinguishes same-named devices and states the scope of a replacement", () => {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <AdminDecision workspace="Workshop" current={current} choice={choice} />,
    );
    for (const label of [loses, gains, privacy, "500", "Lee", "Uma", "Workshop", "111111", "222222"])
      expect(html).toContain(label);
    const revoke = renderToStaticMarkup(
      <AdminDecision workspace="Workshop" current={current} choice={null} />,
    );
    expect(revoke).toContain(loses);
    expect(revoke).not.toContain(gains);
    const history = renderToStaticMarkup(
      <HistoryEntries
        changes={[{ seq: 1, at: 1, kind: "admin_ended", device: "Lee" }]}
        kinds={historyKinds()}
        filter="all"
        term=""
      />,
    );
    expect(history).toContain(ended);
  });
  it("only offers the delegated ceiling, without reporting private connection counts", () => {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <TeamAgentImpact
        limits={{ a: "view" }}
        review={{
          workspace_id: "ws",
          workspace_name: "Workshop",
          member_name: "Lee",
          revision: "hidden-revision-token",
          agents: [{ id: "a", name: "Orders", maximum: "chat", archived: false }],
          devices: [
            {
              device: { id: "111111", name: "Lee", role: "member", created_at: 1 },
              levels: { a: "chat" },
              fixed: false,
              includes_future: false,
              roles: [],
            },
          ],
        }}
      />,
    );
    expect(html).toContain(ceiling);
    expect(html).not.toContain(live);
    expect(html).not.toContain("hidden-revision-token");
  });
});

it("offers the admin page only when this engine and workspace allow team history", () => {
  function offered(available: boolean, allowed: boolean) {
    return settingsPages({
      has: (op) => available && String(op) === "team_access.history",
      can: (op) => allowed && String(op) === "team_access.history",
      owner: false,
      keepSetup: false,
      desktopHost: false,
      desktopApp: false,
      accountPasskeys: false,
      mayProvision: false,
      mayUseVault: false,
    }).some((p) => p.id === "team-admin");
  }
  expect(offered(false, true)).toBe(false);
  expect(offered(true, false)).toBe(false);
  expect(offered(true, true)).toBe(true);
});

import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  AdminScope,
  availableTargets,
  canUseLegacyGrant,
  chosenTargets,
  grants,
  retainedChoices,
  type Target,
} from "@/features/settings/team-admin-scope";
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

const first: Target = {
  device_id: "dev_333333",
  member: "Lee",
  team_member: true,
  role: "member",
  created_at: 1,
  includes_future: true,
  agents: [
    { id: "agent_010101", name: "Orders", level: "manage", archived: false },
    { id: "agent_020202", name: "Orders", level: "view", archived: false },
    { id: "agent_030303", name: "Hidden", level: "none", archived: false },
  ],
};
const extra: Target = { ...first, device_id: "dev_444444", team_member: false };
const linked = { ...first, device_id: "dev_555555" };
const namesake = { ...choice, member: first.member };
const opposite = { ...namesake, device_id: first.device_id };
const review = {
  workspace_id: "ws",
  workspace_name: "Workshop",
  revision: "v",
  candidates: [namesake, opposite],
  targets: [first, extra, linked, { ...first, device_id: namesake.device_id }],
};

it("keeps namesakes separate and never submits unchecked, hidden or self-linked choices", () => {
  const snapshot = {
    ...review,
    eligible_target_ids: {
      [namesake.device_id]: [first.device_id, extra.device_id],
      [opposite.device_id]: [extra.device_id, linked.device_id, namesake.device_id],
    },
  };
  const visible = availableTargets(snapshot, namesake);
  expect(availableTargets(snapshot, opposite).map((d) => d.device_id)).toEqual([
    extra.device_id,
    linked.device_id,
    namesake.device_id,
  ]);
  expect(visible.map((d) => d.device_id)).toEqual(["dev_333333", "dev_444444"]);
  const edited = chosenTargets(visible, {
    dev_333333: [],
    dev_444444: ["agent_020202", "agent_030303"],
    dev_555555: ["agent_010101"],
  });
  expect(grants(edited)).toEqual({ dev_444444: ["agent_020202"] });
  expect(grants(chosenTargets(visible, {}))).toEqual({});
  expect(first.agents).toHaveLength(3);
  expect(retainedChoices(visible, [{ ...first, identity: "old-room" }])).toEqual({});
  expect(retainedChoices(visible, edited)).toEqual({ dev_444444: ["agent_020202"] });
  const html = renderToStaticMarkup(
    <AdminScope targets={visible} edit={{ choices: grants(edited), change: () => {} }} />,
  );
  expect(html.match(/role="checkbox"/g)).toHaveLength(4);
  expect(html.match(/aria-checked="true"/g)).toHaveLength(1);
  expect(html).not.toContain("Hidden");
  expect(html).not.toContain("555555");
  expect(html).not.toContain("222222");
  expect(html).toContain("333333");
  expect(html).toContain("444444");
});

it("drops stale choices after a review changes and never infers saved membership on older engines", () => {
  const fresh = {
    ...review,
    revision: "new",
    eligible_target_ids: { [namesake.device_id]: [extra.device_id, "removed"] },
  };
  const options = availableTargets(fresh, namesake);
  expect(options.map((d) => d.device_id)).toEqual([extra.device_id]);
  expect(retainedChoices(options, [first, linked])).toEqual({});
  expect(availableTargets(fresh, opposite)).toEqual([]);
  expect(canUseLegacyGrant({ ...fresh, targets: [] }, namesake)).toBe(false);
  expect(canUseLegacyGrant({ ...fresh, targets: [] }, opposite)).toBe(false);
  expect(availableTargets(review, namesake).map((d) => d.device_id)).toEqual([extra.device_id]);
  const legacy = { ...review, targets: undefined };
  expect(availableTargets(legacy, namesake)).toEqual([]);
  expect(canUseLegacyGrant(legacy, namesake)).toBe(true);
  const uncertain = { ...review, targets: [linked] };
  expect(availableTargets(uncertain, namesake)).toEqual([]);
  expect(canUseLegacyGrant(uncertain, namesake)).toBe(false);
  expect(
    canUseLegacyGrant({ ...uncertain, eligible_target_ids: { [namesake.device_id]: [] } }, namesake),
  ).toBe(false);
});

it.each([
  ["en", "Previous choices", "Other agents keep", "lower only these levels"],
  ["hi", "पिछली मंज़ूरी", "दूसरे एजेंटों", "सिर्फ़ ये स्तर"],
] as const)(
  "shows old and replacement levels and a one-device reduction in %s",
  (language, prior, others, limits) => {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(
      <AdminDecision
        workspace="Workshop"
        current={choice}
        choice={choice}
        prior={chosenTargets([first], { dev_333333: ["agent_010101"] })}
        targets={chosenTargets([extra], { dev_444444: ["agent_020202"] })}
      />,
    );
    for (const text of [prior, limits, "333333", "444444", "010101", "020202", "Workshop"])
      expect(html).toContain(text);
    expect(html).not.toContain("Hidden");
    const change = renderToStaticMarkup(
      <TeamAgentImpact
        limits={{ a: "none" }}
        review={{
          target: "private-key",
          targets: [{ key: "private-key", member: "Lee", suffix: "444444" }],
          workspace_id: "ws",
          workspace_name: "Workshop",
          revision: "private-revision",
          member_name: "Lee",
          agents: [{ id: "a", name: "Orders", archived: false, maximum: "chat" }],
          devices: [
            {
              device: { id: "444444", name: "Lee", role: "member", created_at: 1 },
              roles: [],
              levels: { a: "chat" },
              fixed: true,
              includes_future: false,
            },
          ],
        }}
      />,
    );
    for (const text of [others, "Orders", "444444", "→"]) expect(change).toContain(text);
    expect(change).not.toContain("private-");
    expect(change).not.toContain("Agent access in this workspace will be closed.");
  },
);

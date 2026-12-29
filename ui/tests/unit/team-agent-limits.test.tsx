import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Device, DeviceTeam, Workspace } from "@/contracts";
import { TeamAccess } from "@/features/settings/team-access";
import { deviceImpact, TeamAgentImpact, type TeamAgentReview } from "@/features/settings/team-agent-limits";
import { prefs } from "@/kit/prefs";

const context = vi.hoisted(() => ({ owner: true, workspace: "shop", supported: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({}),
  useHas: () => true,
  useOperations: () => ({
    data: new Set(context.supported ? ["devices.review_team_agents", "devices.limit_team_agents"] : []),
  }),
  useWorkspace: () => ({ id: context.workspace }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => context.owner }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  useNow: () => 1000,
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  context.owner = true;
  context.workspace = "shop";
  context.supported = true;
});

const review: TeamAgentReview = {
  revision: "sample-revision",
  workspace_id: "shop",
  workspace_name: "Workshop",
  personal_id: "lee",
  member_name: "Lee",
  agents: [
    { id: "a", name: "Orders", archived: false, maximum: "manage" },
    { id: "b", name: "Returns", archived: false, maximum: "chat" },
  ],
  devices: [
    {
      device: { id: "phone-1", name: "Phone", role: "member", created_at: 100 },
      roles: ["Sales"],
      levels: { a: "manage", b: "chat" },
      fixed: false,
      includes_future: false,
      live: 2,
    },
    {
      device: { id: "tablet-2", name: "Tablet", role: "viewer", created_at: 110 },
      roles: [],
      levels: { a: "view" },
      fixed: true,
      includes_future: false,
      live: 0,
    },
  ],
  invites: [{ id: "invite", name: "Extra phone", expires_at: 5000 }],
};
const limits = { a: "chat", b: "none" } as const;

it("keeps stricter and absent device grants and distinguishes an unchanged viewer", () => {
  expect(deviceImpact(review.devices[0]!, limits)).toEqual({ after: limits, changed: true });
  expect(deviceImpact(review.devices[1]!, limits)).toEqual({ after: { a: "view" }, changed: false });
  expect(deviceImpact({ ...review.devices[1]!, fixed: false, includes_future: true }, limits).changed).toBe(
    true,
  );
});

it("distinguishes agents with the same name in the confirmation", () => {
  prefs.set({ ...original, language: "en" });
  const duplicate = {
    ...review,
    agents: review.agents.map((agent) => ({ ...agent, name: "Orders", archived: agent.id === "b" })),
  };
  const html = renderToStaticMarkup(<TeamAgentImpact review={duplicate} limits={limits} />);
  expect(html).toContain("Orders · a");
  expect(html).toContain("Orders · b · Archived");
});

describe.each([
  [
    "en",
    "Open connections when checked · 2",
    "After reconnecting",
    "No change",
    "Unused invitations to cancel",
    "previously",
  ],
  [
    "hi",
    "जाँच के समय खुले कनेक्शन · 2",
    "फिर से जुड़ने पर",
    "कोई बदलाव नहीं",
    "इस्तेमाल न किए गए निमंत्रण जो रद्द होंगे",
    "पहले",
  ],
] as const)("team agent limits in %s", (language, live, after, unchanged, cancel, prior) => {
  it("shows each device, role, change and pending invite without the revision", () => {
    prefs.set({ ...original, language });
    const html = renderToStaticMarkup(<TeamAgentImpact review={review} limits={limits} />);
    for (const label of [
      "Phone",
      "Tablet",
      "Sales",
      "Orders",
      "Returns",
      "Extra phone",
      live,
      after,
      unchanged,
      cancel,
      prior,
    ])
      expect(html).toContain(label);
    expect(html).not.toContain(review.revision);
  });
});

it("offers review only to the owner in the shared room with a confirmed device and both operations", () => {
  prefs.set({ ...original, language: "en" });
  const team: DeviceTeam = {
    id: "team",
    first_id: "lee",
    first_name: "Lee",
    second_id: "nila",
    second_name: "Nila",
    shared_id: "shop",
    created_at: 100,
  };
  const room: Workspace = {
    id: "shop",
    name: "Workshop",
    kind: "business",
    state: "active",
    currency: "INR",
    timezone: "Asia/Kolkata",
    language: "en",
    created_at: 100,
    updated_at: 100,
    settings: {},
  };
  const device: Device = {
    ...review.devices[0]!.device,
    team_room: "lee",
    workspaces: ["lee", "shop"],
    before_choosing: false,
    live: 2,
  };
  const shown = (changes: Partial<Device> = {}) =>
    renderToStaticMarkup(
      <TeamAccess
        teams={[team]}
        workspaces={[room]}
        devices={[{ ...device, ...changes }]}
        pending={[]}
        add={vi.fn()}
      />,
    ).includes("Review agent access for Lee");
  expect(shown()).toBe(true);
  expect(shown({ role: "owner" })).toBe(false);
  expect(shown({ team_room: null })).toBe(false);
  expect(shown({ directory_managed: true })).toBe(false);
  expect(shown({ workspaces: ["lee"] })).toBe(false);
  context.owner = false;
  expect(shown()).toBe(false);
  context.owner = true;
  context.workspace = "lee";
  expect(shown()).toBe(false);
  context.workspace = "shop";
  context.supported = false;
  expect(shown()).toBe(false);
});

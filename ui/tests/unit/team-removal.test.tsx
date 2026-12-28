import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeviceTeam, PendingPairing, Workspace } from "@/contracts";
import { TeamAccess } from "@/features/settings/team-access";
import { removalProblem, TeamRemovalImpact, type TeamRemovalReview } from "@/features/settings/team-removal";
import { prefs } from "@/kit/prefs";

const context = vi.hoisted(() => ({ workspace: "workshop", owner: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({}),
  useHas: () => true,
  useOperations: () => ({
    data: new Set(["devices.preview_remove_team_member", "devices.remove_team_member"]),
  }),
  useWorkspace: () => ({ id: context.workspace }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => context.owner }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  useNow: () => 1000,
  Time: ({ at }: { at: number }) => <time dateTime={new Date(at).toISOString()}>{at}</time>,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  context.workspace = "workshop";
  context.owner = true;
});

const review: TeamRemovalReview = {
  revision: "synthetic-review",
  workspace_id: "workshop",
  workspace_name: "Workshop",
  personal_id: "workspace-lee",
  member_name: "Lee",
  devices: [
    { id: "desk", name: "Desk computer", role: "member", platform: "desktop", created_at: 1000 },
    { id: "pad", name: "Review tablet", role: "viewer", platform: null, created_at: 2000 },
  ],
  invites: [{ id: "invite", name: null, expires_at: 6000 }],
};

describe.each([
  [
    "en",
    "Confirmed devices losing access",
    "Unused invitations to cancel",
    "Unnamed invitation",
    "reconnect",
    "Team access changed",
    "same reviewed removal",
    "No unused invitations",
    "This teammate has no confirmed devices",
  ],
  [
    "hi",
    "पुष्टि किए गए डिवाइस जिनकी पहुँच हटेगी",
    "इस्तेमाल न किए गए निमंत्रण जो रद्द होंगे",
    "बिना नाम का निमंत्रण",
    "फिर जुड़ सकेंगे",
    "टीम की पहुँच बदल गई है",
    "वही कार्रवाई फिर से आज़मा सकते हैं",
    "कोई इस्तेमाल न किया गया निमंत्रण नहीं है",
    "इस टीम सदस्य के किसी पुष्टि किए गए डिवाइस के पास",
  ],
] as const)(
  "team removal review in %s",
  (language, devices, invites, unnamed, reconnect, conflict, retry, empty, noDevices) => {
    it("names the affected devices and invitations and describes scoped access", () => {
      prefs.set({ ...original, language });
      const markup = renderToStaticMarkup(<TeamRemovalImpact review={review} />);
      expect(markup).toContain(`aria-label="${devices}"`);
      expect(markup).toContain(`aria-label="${invites}"`);
      expect(markup).toContain("Desk computer");
      expect(markup).toContain("Review tablet");
      expect(markup).toContain(unnamed);
      expect(markup).toContain(reconnect);
      expect(markup).not.toContain(review.revision);
      expect(renderToStaticMarkup(<TeamRemovalImpact review={{ ...review, invites: [] }} />)).toContain(
        empty,
      );
    });

    it("shows which invitations will be cancelled when nobody has paired", () => {
      prefs.set({ ...original, language });
      const markup = renderToStaticMarkup(<TeamRemovalImpact review={{ ...review, devices: [] }} />);
      expect(markup).toContain(noDevices);
      expect(markup).toContain(`aria-label="${invites}"`);
      expect(markup).toContain(unnamed);
      expect(markup).not.toContain(`aria-label="${devices}"`);
      expect(markup).not.toContain(reconnect);
    });

    it("gives different recovery instructions for changed access and an uncertain reply", () => {
      prefs.set({ ...original, language });
      expect(removalProblem("conflict")).toContain(conflict);
      expect(removalProblem("uncertain")).toContain(retry);
    });
  },
);

it("offers removal for an attributable invitation to the open workspace", () => {
  prefs.set({ ...original, language: "en" });
  const target = "Review removal of Lee from this workspace";
  const teams: DeviceTeam[] = [
    {
      id: "team",
      shared_id: review.workspace_id,
      first_id: review.personal_id,
      first_name: "Lee",
      second_id: "workspace-nila",
      second_name: "Nila",
      created_at: 500,
    },
  ];
  const workspaces: Workspace[] = [
    {
      id: review.workspace_id,
      name: review.workspace_name,
      kind: "business",
      currency: "INR",
      timezone: "Asia/Kolkata",
      language: "en",
      state: "active",
      settings: {},
      created_at: 500,
      updated_at: 500,
    },
  ];
  const invite: PendingPairing = {
    id: "synthetic-invite",
    name: "Lee",
    role: "member",
    team_room: review.personal_id,
    workspaces: [review.workspace_id, review.personal_id],
    expires_at: 3000,
  };
  const access = (pending: PendingPairing) =>
    renderToStaticMarkup(
      <TeamAccess teams={teams} workspaces={workspaces} devices={[]} pending={[pending]} add={vi.fn()} />,
    );
  expect(access(invite)).toContain(target);
  expect(access({ ...invite, workspaces: [review.personal_id, "unrelated"] })).not.toContain(target);
  expect(access({ ...invite, team_room: null })).not.toContain(target);
  expect(access({ ...invite, expires_at: 1000 })).not.toContain(target);
  expect(access({ ...invite, role: "owner" })).not.toContain(target);
  context.workspace = "unrelated";
  expect(access(invite)).not.toContain(target);
  context.workspace = review.workspace_id;
  context.owner = false;
  expect(access(invite)).not.toContain(target);
});

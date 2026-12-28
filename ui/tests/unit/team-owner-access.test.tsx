import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { DeviceTeam } from "@/contracts";
import { TeamAccess } from "@/features/settings/team-access";
import {
  OwnerAccessChoice,
  ownerAccessProblem,
  type OwnerAccessReview,
} from "@/features/settings/team-owner-access";
import { prefs } from "@/kit/prefs";

const context = vi.hoisted(() => ({ host: true, operations: new Set<string>() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({}),
  useHas: () => true,
  useOp: () => ({ data: { host_owner: context.host } }),
  useOperations: () => ({ data: context.operations }),
  useWorkspace: () => ({ id: "workshop" }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  useNow: () => 1000,
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const original = prefs.get();
const operations = ["devices.review_owner_access", "devices.end_owner_access"];
afterEach(() => {
  prefs.set(original);
  context.host = true;
});

const review: OwnerAccessReview = {
  revision: "synthetic-review",
  devices: [
    { id: "desk", name: "Desk computer", platform: "desktop", created_at: 1000, last_seen_at: 3000 },
    { id: "phone", name: "Old phone", platform: null, created_at: 2000, last_seen_at: null },
  ],
  invites: [{ id: "code", name: null, expires_at: 6000 }],
};
const choice = (shown: OwnerAccessReview, chosen: string[] = []) =>
  renderToStaticMarkup(<OwnerAccessChoice review={shown} chosen={chosen} onChange={vi.fn()} />);

describe.each([
  [
    "en",
    "Devices with owner access",
    "Unused owner codes to cancel",
    "No other device",
    "Owner access changed",
    "same change",
  ],
  [
    "hi",
    "मालिक की पहुँच वाले डिवाइस",
    "इस्तेमाल न किए गए मालिक के कोड",
    "किसी दूसरे डिवाइस",
    "पहुँच बदल गई है",
    "यही बदलाव",
  ],
] as const)("owner access review in %s", (language, devices, codes, none, conflict, retry) => {
  it("names every device and code, and chooses none for the owner", () => {
    prefs.set({ ...original, language });
    const markup = choice(review);
    expect(markup).toContain(`aria-label="${devices}"`);
    expect(markup).toContain(codes);
    expect(markup).toContain("Desk computer");
    expect(markup).toContain("Old phone");
    expect(markup).not.toContain(review.revision);
    expect(markup).not.toContain('aria-checked="true"');
    expect(choice(review, ["desk"]).match(/aria-checked="true"/g)).toHaveLength(1);
    expect(choice({ ...review, devices: [], invites: [] })).toContain(none);
  });

  it("tells changed access from an uncertain reply", () => {
    prefs.set({ ...original, language });
    expect(ownerAccessProblem("conflict")).toContain(conflict);
    expect(ownerAccessProblem("uncertain")).toContain(retry);
  });
});

it("is offered beside a saved team only on the host computer, when the engine has both operations", () => {
  prefs.set({ ...original, language: "en" });
  const team: DeviceTeam = {
    id: "team",
    shared_id: "workshop",
    first_id: "room-lee",
    first_name: "Lee",
    second_id: "room-nila",
    second_name: "Nila",
    created_at: 500,
  };
  const access = () =>
    renderToStaticMarkup(
      <TeamAccess teams={[team]} workspaces={[]} devices={[]} pending={[]} add={vi.fn()} />,
    );
  context.operations = new Set(operations);
  expect(access()).toContain("Review owner access");
  context.host = false;
  expect(access()).not.toContain("Review owner access");
  context.host = true;
  context.operations = new Set([operations[0]!]);
  expect(access()).not.toContain("Review owner access");
});

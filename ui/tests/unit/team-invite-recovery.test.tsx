import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Device, DeviceTeam, Workspace } from "@/contracts";
import { TeamSetup } from "@/features/settings/team-setup";
import { ReconnectDetails, ReconnectServer } from "@/features/settings/server-reconnect";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({ host: true, supported: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: () => ({ data: { host_owner: state.host } }),
  useOperations: () => ({ data: new Set(state.supported ? ["servers.reconnect"] : []) }),
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  state.host = state.supported = true;
});

const team: DeviceTeam = {
  id: "sample-team",
  shared_id: "studio",
  first_id: "lee",
  first_name: "Lee",
  second_id: "mia",
  second_name: "Mia",
  created_at: 100,
};
const device: Device = {
  id: "tablet",
  name: "Lee",
  role: "member",
  created_at: 200,
  live: 1,
  before_choosing: false,
  workspaces: ["studio", "lee"],
};
function reload() {
  const call = vi.fn().mockResolvedValue({ ok: true });
  const setup = new TeamSetup({ call }, { id: "studio" } as Workspace, "Lee", "Mia", "Workshop", {}, team);
  return { setup, call };
}

it("requires a confirmed personal workspace on reload and the exact invitation during pairing", () => {
  const { setup } = reload();
  const person = setup.members[0];
  expect(setup.joined(person, [device])).toBe(false);
  const confirmed = { ...device, name: "Desk", team_room: "lee" };
  expect(setup.joined(person, [confirmed])).toBe(true);
  expect(setup.joined(person, [{ ...confirmed, workspaces: ["lee", "mia"] }])).toBe(false);
  person.invite = { id: "one", code: "", role: "member", expires_at: 500 };
  expect(setup.joined(person, [confirmed])).toBe(false);
  expect(setup.joined(person, [{ ...confirmed, pairing_id: "two" }])).toBe(false);
  expect(setup.joined(person, [{ ...confirmed, pairing_id: "one" }])).toBe(true);
});

it("cancels the other ticket even if one was just redeemed, and retains only the unresolved one", async () => {
  const { setup, call } = reload();
  for (const person of setup.members)
    person.invite = { id: person.name, code: "", role: "member", expires_at: 500 };
  call.mockRejectedValueOnce(new Error("joined"));
  await expect(setup.cancel([])).rejects.toThrow("joined");
  expect(call.mock.calls).toEqual([
    ["devices.pair_cancel", { id: "Lee" }],
    ["devices.pair_cancel", { id: "Mia" }],
  ]);
  expect(setup.members[1].invite).toBeUndefined();
  await setup.cancel([{ ...device, team_room: "lee", pairing_id: "Lee" }]);
  expect(call).toHaveBeenCalledTimes(2);
});

const server = {
  id: "srv",
  name: "Studio",
  url: "http://127.0.0.1:4690",
  added_at: 100,
  state: "refused" as const,
};
it.each([
  ["en", "every workspace", "Reconnect server"],
  ["hi", "हर कार्यक्षेत्र", "सर्वर फिर से जोड़ें"],
] as const)(
  "states the exact address and full owner scope, and gates reconnect on the local host in %s",
  (language, scope, button) => {
    prefs.set({ ...original, language });
    const details = renderToStaticMarkup(<ReconnectDetails server={server} />);
    expect(details).toContain(server.url);
    expect(details).toContain(scope);
    expect(details).toContain("chausar pair --role owner");
    const render = () => renderToStaticMarkup(<ReconnectServer server={server} refresh={vi.fn()} />);
    expect(render()).toContain(button);
    state.host = false;
    expect(render()).toBe("");
    state.host = true;
    state.supported = false;
    expect(render()).toBe("");
  },
);

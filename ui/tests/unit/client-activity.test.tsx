import { renderToStaticMarkup } from "react-dom/server";
import { Tooltip } from "radix-ui";
import { beforeEach, expect, it, vi } from "vitest";
import { ClientActivity } from "@/features/computer/client-activity";
import { prefs } from "@/kit/prefs";

const state = vi.hoisted(() => ({
  host: true,
  online: true,
  available: true,
  fresh: true,
  failed: false,
  empty: false,
  read: vi.fn(),
}));
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "local" }),
  useWorkspace: () => ({ id: "shop", name: "Paper shop" }),
  useStatus: () => ({ state: state.online ? "online" : "offline" }),
  useHas: () => state.available,
  useOp: (op: string, input: unknown, options: unknown) => {
    if (op === "people.me") return { data: { host_owner: state.host } };
    state.read(op, input, options);
    return {
      isFetchedAfterMount: state.fresh,
      error: state.failed ? { message: "Unavailable" } : undefined,
      data: {
        checked_at: 1234,
        before: state.empty ? null : "dev_00112233",
        clients: state.empty
          ? []
          : [
              {
                device_id: "dev_44556677",
                invitation: "Workshop",
                connected: true,
                work: [
                  { agent_id: "a", state: "waiting", file: "requested", updated_at: 1233 },
                  { agent_id: "b", state: "ended", file: "submitted", updated_at: 1232 },
                ],
              },
              {
                device_id: "dev_00112233",
                name: "Fake host",
                connected: false,
                more: true,
                work: [
                  { agent_id: "c", state: "active", file: null, updated_at: 1231 },
                  { agent_id: "d", state: "stale", file: "expired", updated_at: 1230 },
                  { agent_id: "e", state: "stopped", file: "declined", updated_at: 1229 },
                ],
              },
            ],
      },
    };
  },
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({
    byId: new Map([
      ["a", { name: "Mira", workspace_id: "shop" }],
      ["b", { name: "Sana", workspace_id: "shop" }],
      ["c", { name: "Mohan", workspace_id: "shop" }],
      ["d", { name: "Wrong workspace", workspace_id: "elsewhere" }],
      ["e", { name: "/private/path", workspace_id: "shop" }],
    ]),
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Time: ({ at }: { at: number }) => <time>{at}</time>,
}));

const render = () =>
  renderToStaticMarkup(
    <Tooltip.Provider>
      <ClientActivity />
    </Tooltip.Provider>,
  );
const original = prefs.get();
beforeEach(() => {
  Object.assign(state, {
    host: true,
    online: true,
    available: true,
    fresh: true,
    failed: false,
    empty: false,
  });
  state.read.mockClear();
  prefs.set({ ...original, language: "en" });
  return () => prefs.set(original);
});

it("keeps the device connection separate from the agent's work in both languages", () => {
  const html = render();
  expect(state.read).toHaveBeenCalledWith(
    "computer.client_activity",
    { before: undefined },
    expect.objectContaining({
      every: 30000,
      topics: expect.arrayContaining(["devices", "runs", "messages"]),
    }),
  );
  expect(html).toContain('aria-label="Work from linked devices"');
  expect(html).toContain('aria-label="Refresh linked device activity"');
  expect(html).toContain("Paper shop");
  expect(html).toMatch(
    /Workshop.*Device 44556677.*Connected to this server.*Mira.*Asked for one local file.*Waiting.*Sana.*One local file submitted.*Ended/,
  );
  expect(html).toMatch(
    /Device 00112233.*Disconnected from this server.*Mohan.*Direct chat.*Working.*Local file request expired.*No recent update.*Local file request declined.*Stopped/,
  );
  expect(html).not.toMatch(/Fake host|Wrong workspace|private|Take control|Stop now/);
  expect(html).toContain("More devices");
  prefs.set({ ...original, language: "hi" });
  const hindi = render();
  expect(hindi).toContain("जुड़े डिवाइसों से आया काम");
  expect(hindi).toContain("डिवाइस 00112233");
  expect(hindi).toContain("डिवाइस की एक फ़ाइल माँगी");
  expect(hindi).toContain("इस सर्वर से कनेक्शन नहीं है");
  expect(hindi).not.toMatch(/Linked devices|No recent update|Working|Direct chat|Expired/);
});

it("hides cached data on disconnect, lost rights, older engines and failed reads", () => {
  for (const key of ["online", "host", "available"] as const) {
    state[key] = false;
    expect(render()).toBe("");
    state[key] = true;
  }
  expect(state.read).not.toHaveBeenCalled();
  state.fresh = false;
  expect(render()).not.toContain("Workshop");
  state.failed = true;
  const failure = render();
  expect(failure).toContain('role="alert"');
  expect(failure).not.toContain("Workshop");
  state.fresh = true;
  state.failed = false;
  state.empty = true;
  expect(render()).toContain("No devices linked to this workspace.");
});

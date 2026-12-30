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
  restart: false,
  legacy: false,
}));
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "local" }),
  useWorkspace: () => ({ id: "shop", name: "Paper shop" }),
  useStatus: () => ({ state: state.online ? "online" : "offline" }),
  useHas: () => state.available,
  useEvents: vi.fn(),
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
                last_seen_at: 40,
                current: [
                  {
                    work: { agent_id: "agt_00112233", state: "waiting", file: "requested", updated_at: 1233 },
                    requests: 6,
                  },
                  {
                    work: { agent_id: "helper", state: "queued", file: null, updated_at: 1232 },
                    requests: 1,
                  },
                ],
                work: [
                  { agent_id: "agt_00112233", state: "waiting", file: "requested", updated_at: 1233 },
                  { agent_id: "b", state: "ended", file: "submitted", updated_at: 1232 },
                  { agent_id: "agt_00445566", state: "ended", file: null, updated_at: 1231 },
                  { agent_id: "agt_00778899", state: "ended", file: null, updated_at: 1230 },
                  { agent_id: "agt_ab12345678", state: "ended", file: null, updated_at: 1229 },
                ],
              },
              {
                device_id: "dev_00112233",
                name: "Fake host",
                connected: false,
                last_seen_at: 100,
                disconnected_at: state.restart ? null : 1020,
                older: { device_id: "dev_00112233", at: 1220, key: "opaque-tie" },
                current: state.legacy
                  ? undefined
                  : [
                      {
                        work: { agent_id: "agt_aa123456", state: "active", file: null, updated_at: 1231 },
                        requests: 1,
                      },
                      {
                        work: { agent_id: "d", state: "stale", file: "expired", updated_at: 1230 },
                        requests: 1,
                      },
                    ],
                more: true,
                work: [
                  { agent_id: "agt_aa123456", state: "active", file: null, updated_at: 1231 },
                  { agent_id: "d", state: "stale", file: "expired", updated_at: 1230 },
                  { agent_id: "e", state: "stopped", file: "declined", updated_at: 1229 },
                  { agent_id: "agt_99001122", state: "ended", file: null, updated_at: 1228 },
                ],
              },
            ],
      },
    };
  },
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({
    byId: new Map(
      [
        { id: "agt_00112233", name: "Mira", state: "active", role: "Orders" },
        { id: "b", name: "Sana" },
        { id: "helper", name: "Rina" },
        { id: "agt_aa123456", name: "Mohan", state: "active" },
        { id: "d", name: "Wrong workspace", workspace_id: "elsewhere" },
        { id: "e", name: "/private/path" },
        { id: "agt_00445566", name: "Mira", state: "archived", role: "Sales" },
        { id: "agt_00778899", name: "Mіra", state: "active", role: "private\\role" },
        { id: "agt_99001122", name: "Hidden name", hidden: true },
        { id: "agt_bb123456", name: "Mohan", state: "archived" },
      ].map((a) => [a.id, { workspace_id: "shop", ...a }]),
    ),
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
    restart: false,
    legacy: false,
  });
  state.read.mockClear();
  prefs.set({ ...original, language: "en" });
  return () => prefs.set(original);
});

it("keeps the device connection separate from the agent's work in both languages", () => {
  const html = render();
  expect(state.read).toHaveBeenCalledWith(
    "computer.client_activity",
    { before: undefined, history: undefined },
    expect.objectContaining({
      every: 15000,
      topics: expect.arrayContaining(["devices", "runs", "messages"]),
    }),
  );
  expect(html).toContain('aria-label="Work from linked devices"');
  expect(html).toContain('aria-label="Refresh linked device activity"');
  expect(html).toContain("Paper shop");
  expect(html.indexOf("Device 00112233")).toBeLessThan(html.indexOf("Workshop"));
  expect(html).toContain("Updated <time>1231</time>");
  expect(html).toContain("give them no control of linked devices");
  expect(html).toContain("Working on the server");
  expect(html).toContain("Older activity");
  expect(html).not.toContain("opaque-tie");
  expect(html).toMatch(/Disconnected from this server.*<time>1020<\/time>/);
  expect(html).not.toContain("Last seen");
  expect(html).toMatch(/6 requests.*Waiting.*Rina.*In line.*Recent activity/);
  expect(html.match(/Asked for one local file/g)).toHaveLength(1);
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
  expect(hindi).toContain("सर्वर पर काम जारी है");
  expect(hindi).toContain("6 अनुरोध");
  expect(hindi).toContain("पुरानी गतिविधि");
  expect(hindi).toContain("डिवाइस का नियंत्रण नहीं मिलता");
  expect(hindi).toContain("डिवाइस की एक फ़ाइल माँगी");
  expect(hindi).toContain("इस सर्वर से कनेक्शन नहीं है");
  expect(hindi).not.toMatch(/Linked devices|No recent update|Working|Direct chat|Expired/);
});

it("distinguishes archived, replacement and look-alike agents in both languages", () => {
  for (const [language, agent, archived, unavailable] of [
    ["en", "agent", "Archived", "Agent unavailable"],
    ["hi", "एजेंट", "संग्रह में", "एजेंट उपलब्ध नहीं है"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = render();
    expect(html).toContain(`Mira (${agent}) · Orders · 112233</bdi>`);
    expect(html).toContain(`Mira (${agent}) · Sales · 445566 · ${archived}</bdi>`);
    // Cyrillic і looks like Latin i. A role that resembles a path stays private.
    expect(html).toContain(`Mіra (${agent}) · 778899</bdi>`);
    // A namesake outside this page shares the last six digits.
    expect(html).toContain(`Mohan (${agent}) · agt_aa123456</bdi>`);
    expect(html).toContain(`${unavailable} · 12345678`);
    expect(html).toContain(`${unavailable} · 99001122`);
    expect(html).not.toMatch(/Wrong workspace|Hidden name|private|agt_ab12345678/);
  }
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

it("labels the last authentication separately when the server did not witness a disconnect", () => {
  state.restart = true;
  expect(render()).toMatch(/Disconnected from this server · Last seen <time>100<\/time>/);
  prefs.set({ ...original, language: "hi" });
  expect(render()).toContain("आख़िरी बार दिखा <time>100</time>");
});

it("can read a five-row report from an older server without duplicating an active agent", () => {
  state.legacy = true;
  const html = render();
  expect(html.match(/Mohan \(agent\)/g)).toHaveLength(1);
  expect(html).toContain("No recent update");
});

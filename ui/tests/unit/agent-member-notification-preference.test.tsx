import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Tooltip } from "radix-ui";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Me } from "@/contracts";
import AgentSettingsPanel from "@/features/agents/settings-panel";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  online: true,
  fresh: true,
  me: {} as Me,
  agent: {} as Agent,
  operations: new Set<string>(),
  request: vi.fn(),
  call: vi.fn(),
  action: vi.fn(),
}));

vi.mock("@tanstack/react-query", async (original) => {
  const query = await original<typeof import("@tanstack/react-query")>();
  return {
    ...query,
    useQuery: (options: Parameters<typeof query.useQuery>[0]) => {
      const result = query.useQuery(options);
      return { ...result, isFetchedAfterMount: fixture.fresh && result.data !== undefined };
    },
  };
});

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useEngine: () => ({ call: fixture.call }),
  useCurrentServer: () => ({ id: "desk", url: "http://127.0.0.1:12345", token: "fixture" }),
  useWorkspace: () => ({ id: workspace }),
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useHasAll: (ops: string[]) => ops.every((op) => fixture.operations.has(op)),
  useAction: (op: string) => {
    fixture.action(op);
    return { isPending: false };
  },
  useOp: (op: string, input: unknown, options?: { enabled?: boolean }) => {
    if (options?.enabled === false) return {};
    fixture.request(op, input);
    return { data: op === "people.me" ? fixture.me : fixture.agent };
  },
}));
vi.mock("@/features/agents/agent", () => ({ AgentAbout: () => null }));

const read = "agents.notification_preference";
const save = "agents.set_notification_preference";
const workspace = "print-studio";
const id = "proofreader";
const languageBefore = prefs.get().language;

beforeEach(() => {
  fixture.online = true;
  fixture.fresh = true;
  fixture.me = {
    role: "member",
    device_id: "desk-1",
    may: ["agents.get", read, save],
    agents: { [id]: "view" },
  };
  fixture.agent = {
    id,
    name: "Nila",
    workspace_id: workspace,
    lead: false,
    pinned: false,
    hidden: false,
    position: 0,
    state: "active",
    origin: "owner",
    activity: "idle",
    unread: 0,
    created_at: 0,
    updated_at: 0,
    notify: "everything",
  };
  fixture.operations = new Set([read, save]);
  vi.clearAllMocks();
});

afterEach(() => {
  prefs.set({ ...prefs.get(), language: languageBefore });
});

function render(mode: "inherit" | "nothing" = "inherit") {
  const client = new QueryClient();
  client.setQueryData([read, workspace, { id }], {
    mode,
    default_notify: "everything",
    effective_notify: mode === "inherit" ? "everything" : "nothing",
    revision: "opaque-fixture",
  });
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <Tooltip.Provider>
        <AgentSettingsPanel id={id} />
      </Tooltip.Provider>
    </QueryClientProvider>,
  );
}

it("renders the saved mode and both notice levels for a member with View in English and Hindi", () => {
  const english = render();
  expect(english).toContain('aria-label="Your notice preference"');
  expect(english).toMatch(/role="radio" aria-checked="true"[^>]*value="inherit"/);
  expect(english).toContain("Workspace default · Whenever it finishes or needs me");
  expect(english).toContain("Your current level · Whenever it finishes or needs me");
  expect(english).not.toContain('value="preferences"');
  expect(english).not.toContain("Save notification level");
  expect(fixture.action).toHaveBeenCalledExactlyOnceWith(save);

  prefs.set({ ...prefs.get(), language: "hi" });
  const hindi = render("nothing");
  expect(hindi).toContain('aria-label="सूचनाओं के लिए आपकी पसंद"');
  expect(hindi).toMatch(/role="radio" aria-checked="true"[^>]*value="nothing"/);
  expect(hindi).toContain("कार्यक्षेत्र का डिफ़ॉल्ट · जब भी काम पूरा हो या मेरी ज़रूरत हो");
  expect(hindi).toContain("आपका मौजूदा स्तर · कभी नहीं");
});

it.each(["old engine", "restricted agent", "restricted operation", "viewer", "offline"])(
  "does not mount the personal editor with %s",
  (reason) => {
    if (reason === "old engine") fixture.operations.delete(save);
    if (reason === "restricted agent") fixture.me.agents = {};
    if (reason === "restricted operation") fixture.me.may = ["agents.get", read];
    if (reason === "viewer") fixture.me.role = "viewer";
    if (reason === "offline") fixture.online = false;
    const html = render();
    expect(html).not.toContain("Your notice preference");
    expect(fixture.request).not.toHaveBeenCalledWith("agents.get", { id });
    expect(fixture.action).not.toHaveBeenCalled();
  },
);

it.each([{ hidden: true }, { state: "archived" as const }])(
  "does not expose a disabled agent's preference",
  (change) => {
    fixture.agent = { ...fixture.agent, ...change };
    expect(render()).toContain("Agent settings are unavailable here.");
    expect(fixture.action).not.toHaveBeenCalled();
  },
);

it("keeps the owner tabs with no member editor when both operations are available", () => {
  fixture.me.role = "owner";
  const html = render();
  expect(html).toContain('value="notifications"');
  expect(html).not.toContain("Your notice preference");
  expect(fixture.action).not.toHaveBeenCalled();
});

it("waits for a fresh personal read before showing a cached preference", () => {
  fixture.fresh = false;
  const html = render("nothing");
  expect(html).toContain('aria-label="Loading"');
  expect(html).not.toContain("Your current level");
  expect(html).not.toContain("Save my notice preference");
});

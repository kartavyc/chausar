import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { MarketDetail, MarketInstalled } from "@/contracts";
import type { useCall } from "@/engine";
import { Steps } from "@/features/market/install";
import { saveTemplateRoutine } from "@/features/market/template-routine";
import { prefs } from "@/kit/prefs";

const access = vi.hoisted(() => ({ can: true }));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useCan: () => () => access.can,
  useOwner: () => access.can,
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: () => ({ mutate: vi.fn() }),
}));

const detail = {
  kind: "agent",
  id: "weekly-reporter",
  version: "1.0.0",
  source: { id: "chausar" },
  identity: { kind: "built_in" },
  content: "reviewed",
  blocked: [],
} as unknown as MarketDetail;
const x: MarketInstalled = {
  id: detail.id,
  kind: "agent",
  version: detail.version,
  title: "Reporter",
  installation: "mkp_this",
  items: [{ kind: "agent", id: "agt_this" }],
  health: { state: "needs_you", words: "Needs setup" },
  notes: [],
  with: [],
  steps: [
    { action: "connect", target: "mail", label: "Connect Mail", done: false },
    { action: "connect", target: "github", label: "Connect GitHub", done: true },
    { action: "connect", target: "slack", label: "Connect Slack", done: false },
  ],
};
const agent = {
  id: "agt_this",
  workspace_id: "studio",
  origin: "market:agent/weekly-reporter",
  name: "Reporter",
  state: "active",
  hidden: false,
  lead: false,
};
const page = { ...detail, installed: x };
function install(overrides: Record<string, unknown> = {}, signal = new AbortController().signal) {
  const replies: Record<string, unknown> = {
    "people.me": { role: "owner" },
    "agents.get": agent,
    "market.get": page,
    "routines.list": [],
    ...overrides,
  };
  const call = vi.fn(async (op: string, input: object) => {
    if (op === "routines.save") return { ...input, state: "paused", workspace_id: "studio" };
    if (!(op in replies)) throw new Error(op);
    return replies[op];
  });
  const result = saveTemplateRoutine(
    call as unknown as ReturnType<typeof useCall>,
    detail,
    x,
    "studio",
    "Read my weekly figures.",
    signal,
  );
  return { result, call };
}
afterEach(() => {
  access.can = true;
  prefs.set({ ...prefs.get(), language: "en" });
});

it("shows missing and connected apps together and respects member access", () => {
  const html = renderToStaticMarkup(<Steps x={x} />);
  expect(html).toContain('aria-label="Apps to set up"');
  expect(html).toContain("Connect Mail");
  expect(html).toContain("Connect Slack");
  expect(html).toContain("Connect GitHub");
  expect(html).toContain("Connected");
  expect(html.match(/<button/g)).toHaveLength(2);
  access.can = false;
  prefs.set({ ...prefs.get(), language: "hi" });
  const member = renderToStaticMarkup(<Steps x={x} />);
  expect(member).toContain("जोड़ने के लिए ऐप");
  expect(member).toContain("मालिक से");
  expect(member).not.toContain("<button");
  expect(
    renderToStaticMarkup(<Steps x={{ ...x, steps: x.steps.map((s) => ({ ...s, done: true })) }} />),
  ).toContain("जुड़ गया");
});

it("only saves the reviewed example paused, never a run or a connection", async () => {
  const { call, result } = install();
  await expect(result).resolves.toBe("paused");
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "people.me",
    "agents.get",
    "market.get",
    "routines.list",
    "routines.save",
  ]);
  expect(call).toHaveBeenLastCalledWith("routines.save", {
    title: "Reporter",
    do: { agent_id: "agt_this", prompt: "Read my weekly figures." },
    schedule: { cron: "0 17 * * 5" },
    paused: true,
    quiet: true,
    only_if_new: true,
    catch_up: "skip",
  });
});

it("leaves even an edited paused schedule alone", async () => {
  const { result, call } = install({
    "routines.list": [
      {
        workspace_id: "studio",
        state: "paused",
        do: { agent_id: "agt_this", prompt: "My own reminder" },
        schedule: { cron: "15 9 * * 2" },
      },
    ],
  });
  await expect(result).resolves.toBe("existing");
  expect(call.mock.calls.map(([op]) => op)).not.toContain("routines.save");
});

it("refuses a replaced installation, a changed template, revocation and a workspace switch", async () => {
  for (const changes of [
    { "market.get": { ...page, installed: { ...x, installation: "mkp_other" } } },
    { "market.get": { ...page, content: "changed" } },
    { "agents.get": { ...agent, workspace_id: "elsewhere" } },
    { "agents.get": { ...agent, state: "archived" } },
    { "agents.get": { ...agent, hidden: true } },
    { "people.me": { role: "member" } },
  ]) {
    const { result, call } = install(changes);
    await expect(result).rejects.toMatchObject({ code: "conflict" });
    expect(call.mock.calls.map(([op]) => op)).not.toContain("routines.save");
  }
  const review = new AbortController();
  const { result, call } = install({}, review.signal);
  review.abort();
  await expect(result).rejects.toMatchObject({ name: "AbortError" });
  expect(call.mock.calls.map(([op]) => op)).not.toContain("routines.save");
});
